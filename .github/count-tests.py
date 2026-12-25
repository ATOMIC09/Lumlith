"""Counts the tests in the saved output of
`cargo test --workspace --no-fail-fast -- --show-output` and prints Markdown.

A test that lacks its world, game pack or card says so and passes, so "passed"
alone does not tell how many really ran.
"""

import re
import sys

# The lines the tests print when they skip; a mere mention of "skipped" does not count.
SKIP = re.compile(r"; skipping\b|: skipping |^skipped: ")
# The first reason whose words are in the line wins: a test that lacks several is counted once.
REASONS = [
    ("worlds", ("LUMLITH_DATA",)),
    ("game packs", ("LUMLITH_PACKS",)),
    ("graphics card", ("no graphics card", "no graphics device", "no GPU adapter")),
]
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;")
# The test program that the lines after it come from.
PROGRAM = re.compile(r"^\s*(?:Running (?:unittests )?(.+?) \((.+)\)|Doc-tests (\S+))\s*$")
BLOCK = re.compile(r"^---- (.+) stdout ----$")
FAILED = re.compile(r"^test (.+?)(?: - should panic)? \.\.\. FAILED$")


def program_name(match):
    source, binary, doc = match.groups()
    if doc:
        return f"{doc} (doc)"
    # `target\debug\deps\name-hash.exe` tells the crate or the test file.
    name = re.split(r"[\\/]", binary)[-1].rsplit("-", 1)[0]
    return f"{name} {source.replace(chr(92), '/')}"


def count(lines):
    passed = failed = ignored = results = 0
    skips = {}  # (program, test) -> the line that says so
    failures = []
    program = "?"
    block = None
    open_run = False
    for line in lines:
        line = line.rstrip("\r\n")
        if match := PROGRAM.match(line):
            if open_run:
                failures.append(f"{program}: stopped without a result")
            program, block = program_name(match), None
            open_run = True
        elif match := RESULT.match(line):
            results += 1
            passed += int(match[1])
            failed += int(match[2])
            ignored += int(match[3])
            block, open_run = None, False
        elif match := BLOCK.match(line):
            block = match[1]
        elif line in ("successes:", "failures:"):
            block = None
        elif match := FAILED.match(line):
            failures.append(f"{program}: {match[1]}")
        elif block and SKIP.search(line):
            skips.setdefault((program, block), line.strip())
    if open_run:
        failures.append(f"{program}: stopped without a result")
    if results == 0:
        sys.exit("count-tests: no 'test result' line in the file; did the tests build?")

    # A failed test is counted as failed, even if it also said that it skips.
    for name in failures:
        program, test = name.split(": ", 1)
        skips.pop((program, test), None)
    return passed, failed, ignored, skips, failures


def report(passed, failed, ignored, skips, failures):
    by_reason = {reason: [] for reason, _ in REASONS}
    by_reason["other"] = []
    for test, line in skips.items():
        reason = next(
            (reason for reason, words in REASONS if any(w in line for w in words)),
            "other",
        )
        by_reason[reason].append((test, line))

    out = [
        "## Tests",
        "",
        "| | Tests |",
        "|---|---:|",
        f"| Run in total | {passed + failed} |",
        f"| Really ran and passed | {passed - len(skips)} |",
    ]
    out += [f"| Skipped: {reason} | {len(tests)} |" for reason, tests in by_reason.items()]
    out += [f"| Failed | {failed} |", f"| Ignored | {ignored} |"]
    out += ["", "A test that lacks more than one thing counts under the first above."]
    if by_reason["other"]:
        out += ["", "### Skipped for another reason", ""]
        out += [f"- `{p}: {t}`: {line}" for (p, t), line in by_reason["other"]]
    if failures:
        out += ["", "### Failed", ""]
        out += [f"- `{name}`" for name in failures]
    return "\n".join(out)


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: count-tests.py <saved test output>")
    # Windows would otherwise write its own code page.
    sys.stdout.reconfigure(encoding="utf-8")
    with open(sys.argv[1], encoding="utf-8", errors="replace") as file:
        print(report(*count(file)))


if __name__ == "__main__":
    main()
