"""Replace the VirusTotal links in a release's notes with a table of results.

Runs in release.yml after crazy-max/ghaction-virustotal, whose `analysis` output
(`name=url,name=url`) it reads from ANALYSIS. A file whose scan does not finish in
time keeps a plain link, so a slow or failing VirusTotal never fails the job.
"""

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
    """Return (stats, unix time, SHA-256), or None if the scan is not finished."""
    headers = {"x-apikey": os.environ["VT_API_KEY"]}
    if match := re.search(r"/file-analysis/([^/]+)", url):
        reply = request(f"{VT_API}/analyses/{match[1]}", headers)
        attributes = reply["data"]["attributes"]
        if attributes["status"] != "completed":
            return None
        return attributes["stats"], attributes["date"], reply["meta"]["file_info"]["sha256"]
    # The action links to the file itself when VirusTotal already had it.
    if match := re.search(r"/file/([0-9a-f]{64})", url):
        attributes = request(f"{VT_API}/files/{match[1]}", headers)["data"]["attributes"]
        if not attributes.get("last_analysis_date"):
            return None
        return attributes["last_analysis_stats"], attributes["last_analysis_date"], match[1]
    raise ValueError(f"unexpected report link {url}")


def row(name, url, result):
    if result is None:
        return f"| [`{name}`]({url}) | See report | |"
    stats, when, sha256 = result
    flagged = stats["malicious"] + stats["suspicious"]
    # Engines that timed out or do not support the file type gave no verdict.
    total = flagged + stats["undetected"] + stats["harmless"]
    if total == 0:
        return f"| [`{name}`]({url}) | See report | |"
    day = datetime.fromtimestamp(when, timezone.utc).date()
    link = f"https://www.virustotal.com/gui/file/{sha256}/detection"
    return f"| [`{name}`]({link}) | {flagged} / {total} | {day} |"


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
            except (OSError, ValueError, KeyError) as error:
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
            "| File | Detections | Scanned (UTC) |",
            "|---|---|---|",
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
    before, start, rest = body.partition(START)
    _, end, after = rest.partition(END)
    if not start or not end:
        raise SystemExit("The release notes have no VirusTotal section to replace.")
    request(url, headers, "PATCH", {"body": before + section + after})


if __name__ == "__main__":
    main()
