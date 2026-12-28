"""Replace the VirusTotal links in a release's notes with a table of results.

Runs in release.yml after crazy-max/ghaction-virustotal, whose `analysis` output
(`name=url,name=url`) it reads from ANALYSIS. A file whose scan does not finish in
time keeps a plain link, so a slow or failing VirusTotal never fails the job.
"""

import http.client
import json
import os
import re
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone

START = "<!-- ghaction-virustotal:files:start -->"
END = "<!-- ghaction-virustotal:files:end -->"
VT_API = os.environ.get("VT_API_URL", "https://www.virustotal.com/api/v3")
GITHUB_API = os.environ.get("GITHUB_API_URL", "https://api.github.com")
# The free API allows 4 requests a minute.
REQUEST_GAP = float(os.environ.get("VT_REQUEST_GAP", "16"))
TIME_LIMIT = float(os.environ.get("VT_TIME_LIMIT", "1200"))


def request(url, headers, method="GET", body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=30) as response:
        return json.load(response)


def fetch_result(url):
    """Return (stats, unix time, report link), or None if the scan is not finished."""
    # Trimmed, as the action trims it: a pasted secret can end in a newline.
    headers = {"x-apikey": os.environ["VT_API_KEY"].strip()}
    if match := re.search(r"/file-analysis/([^/]+)", url):
        reply = request(f"{VT_API}/analyses/{match[1]}", headers)
        attributes = reply["data"]["attributes"]
        if attributes["status"] != "completed":
            return None
        sha256 = reply.get("meta", {}).get("file_info", {}).get("sha256")
        link = f"https://www.virustotal.com/gui/file/{sha256}/detection" if sha256 else url
        return attributes["stats"], attributes["date"], link
    # The action links to the file itself when VirusTotal already had it.
    if match := re.search(r"/file/([0-9a-f]{64})", url):
        attributes = request(f"{VT_API}/files/{match[1]}", headers)["data"]["attributes"]
        if not attributes.get("last_analysis_date"):
            return None
        return attributes["last_analysis_stats"], attributes["last_analysis_date"], url
    raise ValueError(f"unexpected report link {url}")


def row(name, url, result):
    if result is None:
        return f"| `{name}` | Not ready | | [View on VirusTotal]({url}) |"
    stats, when, link = result
    flagged = stats["malicious"] + stats["suspicious"]
    # Engines that timed out or do not support the file type gave no verdict.
    total = flagged + stats["undetected"] + stats["harmless"]
    if total == 0:
        return f"| `{name}` | Not ready | | [View on VirusTotal]({url}) |"
    day = datetime.fromtimestamp(when, timezone.utc).date()
    return f"| `{name}` | {flagged} / {total} | {day} | [View on VirusTotal]({link}) |"


def collect(files):
    results = {}
    deadline = time.monotonic() + TIME_LIMIT
    while True:
        for name, url in files:
            if name in results:
                continue
            if time.monotonic() + REQUEST_GAP > deadline:
                return results
            time.sleep(REQUEST_GAP)
            try:
                result = fetch_result(url)
            except (OSError, http.client.HTTPException, ValueError, KeyError) as error:
                print(f"{name}: {error!r}, will retry")
                continue
            if result:
                results[name] = result
                print(f"{name}: {result[0]}")
        if len(results) == len(files):
            return results


def main():
    files = [entry.split("=", 1) for entry in os.environ["ANALYSIS"].split(",") if entry]
    if not files:
        print("::warning::No VirusTotal reports to add.")
        return
    results = collect(files)
    for name, _ in files:
        if name not in results:
            print(f"::warning::No VirusTotal result for {name} in time.")

    section = "\n".join(
        [
            START,
            "### VirusTotal",
            "",
            "| File | Detections | Scanned (UTC) | Report |",
            "|---|---|---|---|",
            *(row(name, url, results.get(name)) for name, url in files),
            "",
            "Counts are from the scan date. The linked reports show the latest results.",
            END,
        ]
    )
    url = f"{GITHUB_API}/repos/{os.environ['GITHUB_REPOSITORY']}/releases/{os.environ['RELEASE_ID']}"
    headers = {
        "Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}",
        "Accept": "application/vnd.github+json",
        "Content-Type": "application/json",
    }
    # Read only now, so edits made during the wait are kept.
    body = request(url, headers)["body"] or ""
    # Whole lines only, as the action matches them: a pull request title in the
    # generated notes could contain the marker text.
    starts = list(re.finditer(rf"^{re.escape(START)}(?=\r?$)", body, re.MULTILINE))
    ends = list(re.finditer(rf"^{re.escape(END)}(?=\r?$)", body, re.MULTILINE))
    if len(starts) != 1 or len(ends) != 1 or starts[0].start() > ends[0].start():
        raise SystemExit("The release notes do not have exactly one VirusTotal section.")
    body = body[: starts[0].start()] + section + body[ends[0].end() :]
    request(url, headers, "PATCH", {"body": body})


if __name__ == "__main__":
    main()
