//! Reads the text of a release into what "What's new" shows: the headings, lists and paragraphs
//! above the heading "Download", with bold words and links. It draws nothing.

/// The most bytes of a text that are read; the panel shows far less.
const MOST: usize = 16 << 10;
/// HTML elements whose content is left out with them.
const WHOLE: [&str; 6] = ["details", "table", "picture", "pre", "script", "style"];

/// What a part of the text is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A heading of any level.
    Heading,
    /// Running text.
    Paragraph,
    /// An entry of a list.
    Item {
        /// 0, or 1 for any deeper level.
        depth: u8,
        /// The number as written, for a numbered list.
        number: Option<String>,
    },
}

/// Words that look the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// The words.
    pub text: String,
    /// Semibold.
    pub bold: bool,
    /// The `https://` address they lead to.
    pub link: Option<String>,
}

/// A heading, paragraph or list entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Which of them.
    pub kind: Kind,
    /// Its words, never empty.
    pub spans: Vec<Span>,
}

/// What is left out from here on.
enum Skip {
    Nothing,
    /// A box, a table: up to an empty line or the next heading or list.
    Rest,
    /// Up to this closing tag.
    Element(&'static str),
}

/// The blocks read so far and the one still open.
#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    open: Option<(Kind, String)>,
    /// The indent of the list's outer level.
    list: Option<usize>,
}

impl Reader {
    /// Ends the open block; false if it is the heading "Download", where the reading ends.
    fn end(&mut self) -> bool {
        let Some((kind, text)) = self.open.take() else {
            return true;
        };
        let spans = spans(&text);
        if spans.is_empty() {
            return true;
        }
        if kind == Kind::Heading {
            let words: String = spans.iter().map(|s| s.text.as_str()).collect();
            if words.eq_ignore_ascii_case("download") {
                return false;
            }
        }
        self.blocks.push(Block { kind, spans });
        true
    }
}

/// The blocks of a release's text, up to its heading "Download".
pub fn read(body: &str) -> Vec<Block> {
    let mut most = body.len().min(MOST);
    while !body.is_char_boundary(most) {
        most -= 1;
    }
    let text = body[..most].replace("\r\n", "\n").replace('\r', "\n");
    let text = without_comments(&text.replace('\t', "    "));

    let mut reader = Reader::default();
    let mut skip = Skip::Nothing;
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        let line = line.trim();
        if let Some(mark) = fence {
            if line.starts_with(mark) {
                fence = None;
            } else if !line.is_empty() {
                // Code is shown as it stands.
                reader.blocks.push(Block {
                    kind: Kind::Paragraph,
                    spans: vec![Span {
                        text: line.to_string(),
                        bold: false,
                        link: None,
                    }],
                });
            }
            continue;
        }
        if let Skip::Element(tag) = skip {
            if closes(line, tag) {
                skip = Skip::Nothing;
            }
            continue;
        }
        if line.is_empty() {
            skip = Skip::Nothing;
            if !reader.end() {
                return reader.blocks;
            }
            continue;
        }
        let heading = heading(line);
        let item = item(line);
        if let Skip::Rest = skip {
            if heading.is_none() && item.is_none() {
                continue;
            }
            skip = Skip::Nothing;
        }
        // A line under a paragraph makes a heading of it.
        if let Some((kind @ Kind::Paragraph, _)) = &mut reader.open
            && (line.bytes().all(|b| b == b'=') || line.bytes().all(|b| b == b'-'))
        {
            *kind = Kind::Heading;
            if !reader.end() {
                return reader.blocks;
            }
            continue;
        }
        if table_rule(line) {
            // The line above was the table's head.
            if reader.open.as_ref().is_some_and(|o| o.1.contains('|')) {
                reader.open = None;
            }
            skip = Skip::Rest;
        }
        let fenced = ["```", "~~~"].into_iter().find(|m| line.starts_with(m));
        let element = WHOLE.into_iter().find(|tag| opens(line, tag));
        let boxed = line.starts_with('>') || line.starts_with('|');
        let left_out = matches!(skip, Skip::Rest) || boxed || element.is_some();
        let starts = left_out || fenced.is_some() || thematic(line);
        if (starts || heading.is_some() || item.is_some()) && !reader.end() {
            return reader.blocks;
        }
        if fenced.is_some() {
            fence = fenced;
        } else if let Some(tag) = element {
            if !closes(line, tag) {
                skip = Skip::Element(tag);
            }
        } else if left_out {
            skip = Skip::Rest;
        } else if thematic(line) {
        } else if let Some(words) = heading {
            reader.list = None;
            reader.open = Some((Kind::Heading, words.to_string()));
            if !reader.end() {
                return reader.blocks;
            }
        } else if let Some((number, words)) = item {
            let depth = match reader.list {
                Some(outer) if indent >= outer + 2 => 1,
                _ => {
                    reader.list = Some(indent);
                    0
                }
            };
            reader.open = Some((Kind::Item { depth, number }, words.to_string()));
        } else if let Some((_, open)) = &mut reader.open {
            open.push(' ');
            open.push_str(line);
        } else {
            if indent == 0 {
                reader.list = None;
            }
            reader.open = Some((Kind::Paragraph, line.to_string()));
        }
    }
    reader.end();
    reader.blocks
}

/// The text without its HTML comments. One that is not closed hides the rest if it starts a
/// line, and is text otherwise.
fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start + 4..].find("-->") {
            Some(end) => rest = &rest[start + 4 + end + 3..],
            None => {
                if out.rsplit('\n').next().is_some_and(|l| l.trim().is_empty()) {
                    return out;
                }
                out.push_str("<!--");
                rest = &rest[start + 4..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether the line starts the element `tag`.
fn opens(line: &str, tag: &str) -> bool {
    let after = line
        .strip_prefix('<')
        .and_then(|l| l.get(..tag.len()).filter(|n| n.eq_ignore_ascii_case(tag)))
        .map(|_| &line[1 + tag.len()..]);
    after.is_some_and(|a| a.is_empty() || a.starts_with([' ', '>', '/']))
}

/// Whether the line ends the element `tag`.
fn closes(line: &str, tag: &str) -> bool {
    line.to_ascii_lowercase().contains(&format!("</{tag}>"))
}

/// The words of a line such as `## Fixed`.
fn heading(line: &str) -> Option<&str> {
    let words = line.trim_start_matches('#');
    let level = line.len() - words.len();
    if !(1..=6).contains(&level) || !(words.is_empty() || words.starts_with(' ')) {
        return None;
    }
    // Closing marks, which stand apart.
    let cut = words.trim_end().trim_end_matches('#');
    let words = if cut.ends_with(' ') { cut } else { words };
    Some(words.trim())
}

/// The number, if any, and the words of a list's entry.
fn item(line: &str) -> Option<(Option<String>, &str)> {
    if thematic(line) {
        return None;
    }
    if let Some(words) = line.strip_prefix(['-', '*', '+']) {
        return words.strip_prefix(' ').map(|w| (None, w.trim_start()));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let after = line.get(digits..)?.strip_prefix(['.', ')'])?;
    let words = after.strip_prefix(' ')?.trim_start();
    (1..=9)
        .contains(&digits)
        .then(|| (Some(line[..=digits].to_string()), words))
}

/// A line that only parts the text, such as `---`.
fn thematic(line: &str) -> bool {
    let mut marks = line.chars().filter(|c| *c != ' ');
    let Some(first @ ('-' | '*' | '_')) = marks.next() else {
        return false;
    };
    let mut count = 1;
    marks.all(|c| {
        count += 1;
        c == first
    }) && count >= 3
}

/// The line between a table's head and its rows.
fn table_rule(line: &str) -> bool {
    line.contains('|')
        && line.contains('-')
        && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// The words of a block with their looks.
fn spans(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    inline(&chars, false, None, &mut out);
    if let Some(last) = out.last_mut() {
        last.text.truncate(last.text.trim_end().len());
    }
    out.retain(|s| !s.text.is_empty());
    out
}

/// Adds words to the last span if they look the same; spaces in a row become one.
fn put(out: &mut Vec<Span>, words: &str, bold: bool, link: Option<&str>) {
    for c in words.chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        let spaced = out.last().is_none_or(|s| s.text.ends_with(' '));
        if c == ' ' && spaced {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.bold == bold && last.link.as_deref() == link => last.text.push(c),
            _ => out.push(Span {
                text: c.to_string(),
                bold,
                link: link.map(str::to_string),
            }),
        }
    }
}

/// Reads the marks within a line. `link` is set inside a link's words, where no other starts.
fn inline(chars: &[char], bold: bool, link: Option<&Option<String>>, out: &mut Vec<Span>) {
    let address = link.and_then(Option::as_deref);
    // The mark that opened bold words here.
    let mut strong: Option<char> = None;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        let heavy = bold || strong.is_some();
        match c {
            '\\' if next.is_some_and(|n| n.is_ascii_punctuation()) => {
                put(out, &chars[at + 1].to_string(), heavy, address);
                at += 2;
                continue;
            }
            '`' => {
                let ticks = run(&chars[at..], '`');
                if let Some(end) = closing_ticks(&chars[at + ticks..], ticks) {
                    let code: String = chars[at + ticks..at + ticks + end].iter().collect();
                    put(out, &code, heavy, address);
                    at += 2 * ticks + end;
                } else {
                    put(out, &"`".repeat(ticks), heavy, address);
                    at += ticks;
                }
                continue;
            }
            // A picture is left out.
            '!' if next == Some('[') => {
                if let Some((_, _, used)) = bracketed(&chars[at + 1..]) {
                    at += 1 + used;
                    continue;
                }
            }
            '[' if link.is_none() => {
                if let Some((words, target, used)) = bracketed(&chars[at..]) {
                    let target = secure(&target).then_some(target);
                    inline(words, heavy, Some(&target), out);
                    at += used;
                    continue;
                }
            }
            '<' => {
                if let Some(end) = chars[at..].iter().position(|&c| c == '>') {
                    let inside: String = chars[at + 1..at + end].iter().collect();
                    let plain = !inside.contains(' ') && inside.contains("://");
                    if plain && link.is_none() {
                        let to = secure(&inside).then_some(inside.as_str());
                        put(out, &inside, heavy, to);
                        at += end + 1;
                        continue;
                    }
                    if is_tag(&inside) {
                        if inside.starts_with("br") {
                            put(out, " ", heavy, address);
                        }
                        at += end + 1;
                        continue;
                    }
                }
            }
            '*' | '_' if next == Some(c) => {
                let before = at.checked_sub(1).map(|i| chars[i]);
                let after = chars.get(at + 2).copied();
                if strong == Some(c) && closes_bold(chars, at, c) {
                    strong = None;
                } else if strong.is_none()
                    && after.is_some_and(|a| !a.is_whitespace())
                    // Underscores within a word are part of it.
                    && (c == '*' || before.is_none_or(|b| !b.is_alphanumeric()))
                    && (at + 3..chars.len()).any(|i| closes_bold(chars, i, c))
                {
                    strong = Some(c);
                } else {
                    put(out, &format!("{c}{c}"), heavy, address);
                }
                at += 2;
                continue;
            }
            _ => {}
        }
        put(out, &c.to_string(), heavy, address);
        at += 1;
    }
}

/// Whether two of `mark` at `at` can end bold words.
fn closes_bold(chars: &[char], at: usize, mark: char) -> bool {
    chars.get(at) == Some(&mark)
        && chars.get(at + 1) == Some(&mark)
        && at > 0
        && !chars[at - 1].is_whitespace()
        && (mark == '*' || chars.get(at + 2).is_none_or(|a| !a.is_alphanumeric()))
}

/// How many of `mark` stand at the start.
fn run(chars: &[char], mark: char) -> usize {
    chars.iter().take_while(|&&c| c == mark).count()
}

/// Where a run of just `ticks` backticks starts.
fn closing_ticks(chars: &[char], ticks: usize) -> Option<usize> {
    let mut at = 0;
    while at < chars.len() {
        match run(&chars[at..], '`') {
            0 => at += 1,
            n if n == ticks => return Some(at),
            n => at += n,
        }
    }
    None
}

/// Of `[words](target)` at the start: the words, the target and the characters it takes.
fn bracketed(chars: &[char]) -> Option<(&[char], String, usize)> {
    // Where the pair that opens at the start closes.
    let pair = |chars: &[char], open: char, close: char| {
        let mut depth = 0;
        chars.iter().position(|&c| {
            depth += i32::from(c == open) - i32::from(c == close);
            depth == 0
        })
    };
    let words = pair(chars, '[', ']')?;
    let rest = &chars[words + 1..];
    if rest.first() != Some(&'(') {
        return None;
    }
    let end = pair(rest, '(', ')')?;
    let inside: String = rest[1..end].iter().collect();
    // A title may follow the address.
    let target = inside.split_whitespace().next().unwrap_or_default();
    let target = target.trim_start_matches('<').trim_end_matches('>');
    Some((&chars[1..words], target.to_string(), words + 2 + end))
}

/// Whether an address may be opened.
fn secure(address: &str) -> bool {
    address.len() > "https://".len()
        && address.starts_with("https://")
        && !address.chars().any(|c| c.is_control() || c == ' ')
}

/// Whether what stands between `<` and `>` is an HTML tag.
fn is_tag(inside: &str) -> bool {
    let name = inside.strip_prefix('/').unwrap_or(inside);
    let end = name
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(name.len());
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && matches!(name[end..].chars().next(), None | Some(' ' | '/'))
}

#[cfg(test)]
mod tests;
