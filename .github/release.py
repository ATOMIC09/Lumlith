"""The steps of a release run that are more than one command: tag, scan, sign, notes."""

import base64
import binascii
import hashlib
import http.client
import json
import os
import re
import string
import subprocess
import sys
import tempfile
import time
import tomllib
import urllib.error
import urllib.request
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
MAX_SIZE = 32_000_000
DONE = "done"
NO_ANSWER = "no answer in time"
KEY_HINT = "the secret VIRUSTOTAL_KEY of the environment release"
UPDATE_HINT = "the secret UPDATE_KEY of the environment release"
# What stands before the 32 bytes of an Ed25519 public key in its DER form.
DER_PREFIX = bytes.fromhex("302a300506032b6570032100")


class Failure(Exception):
    """An error that is reported as one line."""


class TimeUp(Exception):
    """The time for the whole scan is used up."""


def read_tag(tag):
    """Returns the version of the tag and the number of the trial, or None."""
    with open(HERE.parent / "Cargo.toml", "rb") as file:
        version = tomllib.load(file)["workspace"]["package"]["version"]
    match = re.fullmatch(rf"v{re.escape(version)}(?:-try([0-9]+))?", tag)
    if match:
        return version, match[1]
    message = f"The tag is {tag}, but Cargo.toml says {version}."
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(-try[0-9]+)?", tag):
        message += f" A tag has to look like v{version} or v{version}-try1."
    raise Failure(message)


def files_of(folder):
    """The files of the folder, the setup first."""
    folder = Path(folder)
    if not folder.is_dir():
        raise Failure(f"There is no folder {folder}.")
    files = [path for path in folder.iterdir() if path.is_file()]
    if not files:
        raise Failure(f"There are no files in {folder}.")
    return sorted(files, key=lambda path: (path.suffix != ".msi", path.name))


def digest(data):
    return hashlib.sha256(data).hexdigest()


def clean(text):
    """Text from outside, made harmless for a line of Markdown."""
    return " ".join(str(text).replace("`", "").replace("|", "").split())


class NoRedirect(urllib.request.HTTPRedirectHandler):
    # A followed redirect would take the key to another address.
    def redirect_request(self, *args, **kwargs):
        return None


class VirusTotal:
    def __init__(self, key):
        self.key = key
        self.address = os.environ.get("VIRUSTOTAL_ADDRESS", "https://www.virustotal.com")
        # At most 4 requests a minute.
        self.pause = float(os.environ.get("VIRUSTOTAL_PAUSE", "16"))
        self.retry = float(os.environ.get("VIRUSTOTAL_RETRY", "60"))
        self.deadline = time.monotonic() + float(os.environ.get("VIRUSTOTAL_LIMIT", "1800"))
        self.last = None
        self.opener = urllib.request.build_opener(NoRedirect)

    def wait_until(self, moment):
        if moment >= self.deadline:
            raise TimeUp
        while (left := moment - time.monotonic()) > 0:
            time.sleep(left)

    def request(self, path, body=None, content_type=None):
        """Sends one request, again after a passing error, and returns its `data`."""
        headers = {"x-apikey": self.key, "accept": "application/json"}
        if content_type:
            headers["content-type"] = content_type
        url = f"{self.address}/api/v3/{path}"
        while True:
            now = time.monotonic()
            self.wait_until(now if self.last is None else max(now, self.last + self.pause))
            try:
                request = urllib.request.Request(url, data=body, headers=headers)
                with self.opener.open(request, timeout=120) as response:
                    return json.load(response)["data"]
            except urllib.error.HTTPError as error:
                if error.code in (401, 403):
                    raise Failure(f"VirusTotal refuses the key ({error.code}): check {KEY_HINT}.")
                if 300 <= error.code < 400:
                    raise Failure(f"VirusTotal answered with a redirect ({error.code}), which is not followed.")
                if error.code != 429 and error.code < 500:
                    raise Failure(f"VirusTotal answered {error.code} for {path}.")
                problem = f"answer {error.code}"
            except (OSError, http.client.HTTPException, ValueError):
                problem = "network error"
            except (KeyError, TypeError):
                raise Failure(f"VirusTotal answered something unexpected for {path}.")
            finally:
                # Counted from the end, so that a long upload cannot shorten the pause.
                self.last = time.monotonic()
            print(f"{problem}, trying again", flush=True)
            self.wait_until(time.monotonic() + self.retry)

    def upload(self, name, data):
        boundary = uuid.uuid4().hex
        head = (
            f"--{boundary}\r\n"
            f'Content-Disposition: form-data; name="file"; filename="{name}"\r\n'
            "Content-Type: application/octet-stream\r\n\r\n"
        )
        body = head.encode() + data + f"\r\n--{boundary}--\r\n".encode()
        return self.request("files", body, f"multipart/form-data; boundary={boundary}")["id"]


def state_line(result):
    if result["state"] != DONE:
        return result["state"]
    return f"{DONE}, {len(result['alarms'])} of {result['answered']} scanners raise an alarm"


def scan(folder, out):
    key = os.environ.get("VIRUSTOTAL_KEY", "").strip()
    # Anything else cannot stand in a header, and the error would show it.
    if not re.fullmatch(r"[!-~]+", key):
        raise Failure(f"No usable key: set {KEY_HINT}.")
    files = files_of(folder)
    for path in files:
        if path.stat().st_size > MAX_SIZE:
            raise Failure(f"{path.name} is over 32 MB, too big for VirusTotal.")

    results, contents = [], {}
    for path in files:
        data = path.read_bytes()
        contents[path.name] = data
        results.append({"name": path.name, "sha256": digest(data), "state": NO_ANSWER, "answered": 0, "alarms": []})

    service = VirusTotal(key)
    try:
        waiting = []
        for result in results:
            identifier = service.upload(result["name"], contents[result["name"]])
            print(f"{result['name']}: sent", flush=True)
            waiting.append((result, identifier, "sent"))
        while waiting:
            result, identifier, seen = waiting.pop(0)
            try:
                attributes = service.request(f"analyses/{identifier}")["attributes"]
                status = attributes["status"]
                if status == "completed":
                    stats = attributes["stats"]
                    result["answered"] = sum(
                        stats.get(kind, 0) for kind in ("malicious", "suspicious", "undetected", "harmless")
                    )
                    result["alarms"] = [
                        {"scanner": found["engine_name"], "result": found.get("result") or "no name"}
                        for found in attributes["results"].values()
                        if found["category"] in ("malicious", "suspicious")
                    ]
                    result["state"] = DONE
                    print(f"{result['name']}: {state_line(result)}", flush=True)
                    continue
            except (KeyError, TypeError, AttributeError):
                raise Failure(f"VirusTotal answered something unexpected for {result['name']}.")
            if status != seen:
                print(f"{result['name']}: {clean(status)}", flush=True)
            waiting.append((result, identifier, status))
    except TimeUp:
        for result in results:
            if result["state"] != DONE:
                print(f"{result['name']}: {NO_ANSWER}", flush=True)

    out = Path(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(results, indent=2), encoding="utf-8")

    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        rows = ["## VirusTotal", "", "| File | State | Scanners | Alarms |", "|---|---|---:|---|"]
        for result in results:
            alarms = ", ".join(f"{clean(a['scanner'])}: {clean(a['result'])}" for a in result["alarms"])
            answered, alarms = (result["answered"], alarms or "none") if result["state"] == DONE else ("-", "-")
            rows.append(f"| {result['name']} | {result['state']} | {answered} | {alarms} |")
        with open(summary, "a", encoding="utf-8") as file:
            file.write("\n".join(rows) + "\n")


def page_of(result):
    return f"https://www.virustotal.com/gui/file/{result['sha256']}"


def warning(result):
    lines = ["> [!WARNING]"]
    if result["state"] != DONE:
        lines.append(f"> **{result['name']}**: no answer from VirusTotal in time.")
        # There is nothing to report yet.
        advice = f"Look at its [VirusTotal page]({page_of(result)}) first"
    else:
        lines.append(f"> **{result['name']}**: alarm from {len(result['alarms'])} of {result['answered']} scanners.")
        lines.append(">")
        lines += [f"> - {clean(a['scanner'])}: {clean(a['result'])}" for a in result["alarms"]]
        advice = "Report the file first"
    lines += [">", f"> {advice}; remove this box before publishing."]
    return "\n".join(lines)


def only_known_guess(results):
    """Whether all alarms of a whole scan are Microsoft's guesses, none of them about an installer."""
    alarmed = [(result, alarm) for result in results for alarm in result["alarms"]]
    # A file without an answer may yet bring anything.
    return (
        all(result["state"] == DONE for result in results)
        and bool(alarmed)
        and all(
            alarm["scanner"] == "Microsoft" and alarm["result"].endswith("!ml") and not result["name"].endswith(".msi")
            for result, alarm in alarmed
        )
    )


def scan_line(result, guess):
    """The line of one file in the release text; `guess` is what `only_known_guess` says of the scan."""
    if result["state"] != DONE:
        words = "no answer from VirusTotal in time"
    else:
        count = len(result["alarms"])
        verb = "raises" if count == 1 else "raise"
        words = f"{count} of {result['answered']} scanners {verb} an alarm"
        if count:
            named = "; ".join(f"{clean(a['scanner'])}, `{clean(a['result'])}`" for a in result["alarms"])
            words += f": {named}."
            if guess:
                words += (" The ending `!ml` means a guess by machine learning, not a match with a known virus,"
                          " so it may be a false positive.")
    return f"- [{result['name']}]({page_of(result)}): {words}"


def openssl(*arguments):
    """Runs openssl; what it says of an error is not shown, as it may be about the key."""
    try:
        return subprocess.run(["openssl", *arguments], stdin=subprocess.DEVNULL, capture_output=True)
    except OSError:
        raise Failure("The program openssl cannot be run.")


def public_keys(path):
    """The Ed25519 keys of the PUBLIC KEY blocks of a file, each in its DER form."""
    try:
        text = Path(path).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        raise Failure(f"The file with the public key, {path}, cannot be read.")
    keys = []
    for block in re.findall(r"-----BEGIN PUBLIC KEY-----(.*?)-----END PUBLIC KEY-----", text, re.DOTALL):
        try:
            der = base64.b64decode("".join(block.split()), validate=True)
        except binascii.Error:
            continue
        if len(der) == len(DER_PREFIX) + 32 and der.startswith(DER_PREFIX):
            keys.append(der)
    return keys


def sign_message(secret, message, public_file):
    """Signs the message with the private key and checks it; returns the public key and signature."""
    # The folder is only its user's, and it goes whatever happens.
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        key_file = folder / "key.pem"
        with open(os.open(key_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as file:
            file.write(secret.replace("\r\n", "\n").strip().encode() + b"\n")
        # The empty password keeps openssl from asking for one.
        derived = openssl("pkey", "-in", str(key_file), "-passin", "pass:", "-pubout", "-outform", "DER")
        der = derived.stdout
        if derived.returncode or len(der) != len(DER_PREFIX) + 32 or not der.startswith(DER_PREFIX):
            raise Failure(f"The text of {UPDATE_HINT} is no Ed25519 private key.")

        keys = public_keys(public_file)
        if not keys:
            raise Failure(f"There is no public key in {public_file}.")
        if der not in keys:
            raise Failure(f"The private key of {UPDATE_HINT} does not belong to the public key in {public_file}.")

        message_file, signature_file, check_file = folder / "message", folder / "signature", folder / "public.pem"
        message_file.write_bytes(message)
        signed = openssl("pkeyutl", "-sign", "-rawin", "-inkey", str(key_file), "-passin", "pass:",
                         "-in", str(message_file), "-out", str(signature_file))
        if signed.returncode:
            raise Failure("openssl could not sign.")
        # Checked with the key as the repository holds it, not as derived from the private one.
        public = base64.b64encode(keys[keys.index(der)]).decode()
        check_file.write_text(f"-----BEGIN PUBLIC KEY-----\n{public}\n-----END PUBLIC KEY-----\n", encoding="ascii")
        checked = openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", str(check_file),
                          "-in", str(message_file), "-sigfile", str(signature_file))
        signature = signature_file.read_bytes()
        if checked.returncode or len(signature) != 64:
            raise Failure("The signature does not pass its check.")
        return der[len(DER_PREFIX):], signature


def sign(folder, scanned, out):
    tag = os.environ.get("TAG", "")
    read_tag(tag)
    secret = os.environ.get("UPDATE_KEY", "")
    if not secret.strip():
        raise Failure(f"No key: set {UPDATE_HINT}.")

    installers = [path for path in files_of(folder) if path.suffix == ".msi"]
    if len(installers) != 1:
        raise Failure(f"There has to be one installer in {folder}, not {len(installers)}.")
    name, data = installers[0].name, installers[0].read_bytes()
    results = json.loads(Path(scanned).read_text(encoding="utf-8"))
    expected = {result["name"]: result["sha256"] for result in results}
    if name not in expected:
        raise Failure(f"{name} was not scanned.")
    if digest(data) != expected[name]:
        raise Failure(f"{name} is not the file that was scanned.")

    version = tag.removeprefix("v")
    public_file = os.environ.get("UPDATE_PUBLIC_KEY") or HERE.parent / "crates" / "update" / "update-key.pem"
    public, signature = sign_message(secret, f"lumlith-update {version}\n".encode() + data, public_file)
    line = f"<!-- lumlith-update {version} {public[:4].hex()} {signature.hex()} -->"
    Path(out).write_text(line + "\n", encoding="utf-8", newline="\n")
    print(f"{name}: signed as {version}")


def notes(folder, scanned, message_file, line_file, out):
    tag = os.environ.get("TAG", "")
    address = os.environ.get("LUMLITH_SOURCE", "").rstrip("/")
    if not address:
        raise Failure("LUMLITH_SOURCE, the address of the repository, is not set.")
    version, trial = read_tag(tag)
    results = json.loads(Path(scanned).read_text(encoding="utf-8"))

    # The files of the release have to be the ones that were scanned.
    hashes = {path.name: digest(path.read_bytes()) for path in files_of(folder)}
    expected = {result["name"]: result["sha256"] for result in results}
    for name in sorted(hashes.keys() | expected.keys()):
        if name not in hashes:
            raise Failure(f"{name} was scanned but is missing.")
        if name not in expected:
            raise Failure(f"{name} was not scanned.")
        if hashes[name] != expected[name]:
            raise Failure(f"{name} is not the file that was scanned.")

    guess = only_known_guess(results)
    template = (HERE / "release-notes.md").read_text(encoding="utf-8")
    try:
        body = string.Template(template).substitute(
            version=version,
            tag=tag,
            address=address,
            checksums="\n".join(f"{r['sha256']}  {r['name']}" for r in results),
            scan="\n".join(scan_line(r, guess) for r in results),
        )
    except (KeyError, ValueError) as error:
        raise Failure(f"A place in release-notes.md was not filled: {error}.")

    message = Path(message_file).read_text(encoding="utf-8").replace("\r\n", "\n").strip("\n")
    parts = ["**Trial build, not for publishing.**"] if trial is not None else []
    if not guess:
        parts += [warning(r) for r in results if r["state"] != DONE or r["alarms"]]
    parts.append(message if message.strip() else "The tag has no message: write the changes here.")
    parts.append(body.rstrip("\n"))
    parts.append(Path(line_file).read_text(encoding="utf-8").strip())
    Path(out).write_text("\n\n".join(parts) + "\n", encoding="utf-8", newline="\n")
    if guess:
        # The text has no box then, so the log of the run has to ask for the check.
        names = ", ".join(r["name"] for r in results if r["alarms"])
        print(f"::warning::Only Microsoft guesses (!ml) about {names}. Check the files with Defender before publishing.",
              file=sys.stderr)


def tag_command(tag):
    version, trial = read_tag(tag)
    print(f"version={version}")
    print(f"trial={'false' if trial is None else 'true'}")


def main():
    commands = {"tag": (tag_command, 1), "scan": (scan, 2), "sign": (sign, 3), "notes": (notes, 5)}
    command, count = commands.get(sys.argv[1] if len(sys.argv) > 1 else "", (None, 0))
    if command is None or len(sys.argv) != count + 2:
        sys.exit("usage: release.py tag <tag> | scan <folder> <result.json>"
                 " | sign <folder> <result.json> <out file>"
                 " | notes <folder> <result.json> <message file> <line file> <out file>")
    try:
        command(*sys.argv[2:])
    except Failure as failure:
        # Standard output of `tag` goes into a file; GitHub reads commands here too.
        print(f"::error::{failure}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
