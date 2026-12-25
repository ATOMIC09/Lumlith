use super::*;

/// The blocks as short lines: `#` a heading, `-` an item, `*bold*`, `words(address)`.
fn shown(body: &str) -> Vec<String> {
    let block = |b: &Block| {
        let mark = match &b.kind {
            Kind::Heading => "# ".to_string(),
            Kind::Paragraph => String::new(),
            Kind::Item { depth, number } => {
                let inner = if *depth > 0 { "  " } else { "" };
                format!("{inner}{} ", number.as_deref().unwrap_or("-"))
            }
        };
        let words: String = b.spans.iter().map(span).collect();
        format!("{mark}{words}")
    };
    read(body).iter().map(block).collect()
}

fn span(s: &Span) -> String {
    let words = if s.bold {
        format!("*{}*", s.text)
    } else {
        s.text.clone()
    };
    match &s.link {
        Some(link) => format!("{words}({link})"),
        None => words,
    }
}

/// The notes of 1.0.0, shortened.
const FIRST: &str = "First release.

Lumlith shows Minecraft worlds as a map, as an isometric view and as path-traced 3D images. It \
opens Bedrock Edition worlds. Support for Java Edition worlds is planned.

## Download

| File | For |
| --- | --- |
| `lumlith-setup-1.0.0-windows-x64.msi` | Installs Lumlith |

> [!NOTE]
> The files are not signed yet.

## Licence

[AGPL-3.0](https://example.com/LICENSE).

<details>
<summary>SHA-256 checksums</summary>

```
0000  lumlith.msi
```

</details>
";

#[test]
fn the_notes_of_the_first_release() {
    let shown = shown(FIRST);
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0], "First release.");
    assert!(shown[1].ends_with("Support for Java Edition worlds is planned."));
}

const ALL: &str = "## New

- First thing, in
  two lines
- **Bold words** and [links](https://example.com/a_(b) \"title\")
  - deeper, with `--code **as is**`
      - deeper still
1. numbered

### Fixed ###
A paragraph with __strong__ words, a_b__c and \\*stars\\*.
![picture](https://example.com/p.png)
[![badge](https://example.com/b.png)](https://example.com)

| a | b |
|---|---|
| 1 | 2 |

a | b
--|--
1 | 2

> [!NOTE]
> A box.
and its second line

<!-- lumlith-update 1.0.2 00000000 00 -->
<!--
hidden
-->
<p align=\"center\">
  <img src=\"x.png\">
</p>
<details>
<summary>More</summary>

hidden too

</details>
---
Press <kbd>P</kbd>, see <https://example.com/x>.
```
## Download
```
";

#[test]
fn every_form() {
    assert_eq!(
        shown(ALL),
        [
            "# New",
            "- First thing, in two lines",
            "- *Bold words* and links(https://example.com/a_(b))",
            "  - deeper, with --code **as is**",
            "  - deeper still",
            "1. numbered",
            "# Fixed",
            "A paragraph with *strong* words, a_b__c and *stars*.",
            "Press P, see https://example.com/x(https://example.com/x).",
            "## Download",
        ]
    );
}

#[test]
fn windows_line_ends_read_the_same() {
    assert_eq!(read(&ALL.replace('\n', "\r\n")), read(ALL));
    assert_eq!(read(&FIRST.replace('\n', "\r\n")), read(FIRST));
}

#[test]
fn what_is_not_closed_is_text() {
    assert_eq!(shown("**open"), ["**open"]);
    assert_eq!(shown("a ** b ** c"), ["a ** b ** c"]);
    assert_eq!(shown("[words](https://x"), ["[words](https://x"]);
    assert_eq!(shown("[words] alone <b"), ["[words] alone <b"]);
    assert_eq!(shown("`tick and <!-- this"), ["`tick and <!-- this"]);
    assert_eq!(shown("seen\n<!-- not closed\nhidden"), ["seen"]);
}

#[test]
fn only_https_is_a_link() {
    let body = "[a](http://example.com) [b](file:///c) [c](javascript:x) [d](#here) \
                <http://example.com> [e](https://)";
    assert_eq!(shown(body), ["a b c d http://example.com e"]);
}

#[test]
fn nothing_and_no_heading_download() {
    assert_eq!(read(""), []);
    assert_eq!(read("\r\n\r\n   \n"), []);
    assert_eq!(read("## Download\nfile"), []);
    assert_eq!(read("Download\n---\nfile"), []);
    assert_eq!(shown("## Downloads\n\ntext"), ["# Downloads", "text"]);
    assert_eq!(shown("## New\n- one"), ["# New", "- one"]);
}

#[test]
fn a_very_long_word_and_a_very_long_text() {
    let word = "x".repeat(5000);
    assert_eq!(shown(&word), [word.as_str()]);
    // Only the start of a huge text is read, also in the middle of a character.
    let huge = "ü".repeat(MOST);
    assert_eq!(read(&huge)[0].spans[0].text.len(), MOST);
    let marks = "**a [ ".repeat(MOST);
    assert_eq!(read(&marks).len(), 1);
}
