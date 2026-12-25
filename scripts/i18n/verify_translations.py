#!/usr/bin/env python3
"""Check the app's translations against published reference sources.

Sources, in order of authority for this app:

1. YouTube Music itself: the same anonymous Innertube requests the app
   makes (`next`, `search`, `browse`), once with `hl=en` and once with
   the target language. Labels at the same place in both answers pair
   up ("Add to queue" -> "Ajouter à la file d'attente"). The app
   mirrors YouTube Music, so its own wording is the reference.
2. Unicode CLDR (cldr-json): month names, "today" / "yesterday" /
   "this week" / "last week" / "this month", the month + year
   pattern and the language's own name.
3. GNOME translations (GTK, Rhythmbox, GNOME Music, Totem, Files):
   reviewed by each language's GNOME translation team.

A message is checked when its English text equals a reference string
(after normalizing case, accelerators and trailing punctuation). It is
`match` when one source agrees, `differs` when the sources disagree
with it (listed for review), `unchecked` when no source has it. Whole
sentences rarely appear in any source: those need a native speaker.

Usage (stdlib only, needs network):

    python3 -I scripts/i18n/verify_translations.py fr de ja
    python3 -I scripts/i18n/verify_translations.py --glossary fr
    python3 -I scripts/i18n/verify_translations.py --report out.md all

`--glossary` prints reference pairs for the English catalog (for
translators); `--report` writes a Markdown summary. Exit code 1 when a
CLDR check fails (those are exact facts, not style).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import unicodedata
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LOCALES = ROOT / "crates/yutu-ui/assets/locales"
CACHE = Path(os.environ.get("YUTU_I18N_CACHE", ROOT / "target/i18n-refs"))

# App catalog dir -> (YouTube hl, CLDR locale, GNOME po name).
LANGS = {
    "es": ("es", "es", "es"),
    "pt-BR": ("pt", "pt", "pt_BR"),
    "fr": ("fr", "fr", "fr"),
    "de": ("de", "de", "de"),
    "it": ("it", "it", "it"),
    "ru": ("ru", "ru", "ru"),
    "ja": ("ja", "ja", "ja"),
    "ko": ("ko", "ko", "ko"),
    "zh-CN": ("zh-CN", "zh", "zh_CN"),
    "tr": ("tr", "tr", "tr"),
    "id": ("id", "id", "id"),
}

GNOME_PROJECTS = {
    "gtk": "https://gitlab.gnome.org/GNOME/gtk/-/raw/main/po/{po}.po",
    "rhythmbox": "https://gitlab.gnome.org/GNOME/rhythmbox/-/raw/master/po/{po}.po",
    "gnome-music": "https://gitlab.gnome.org/GNOME/gnome-music/-/raw/main/po/{po}.po",
    "totem": "https://gitlab.gnome.org/GNOME/totem/-/raw/master/po/{po}.po",
    "nautilus": "https://gitlab.gnome.org/GNOME/nautilus/-/raw/main/po/{po}.po",
}

CLDR = "https://raw.githubusercontent.com/unicode-org/cldr-json/main/cldr-json"

YTM = "https://music.youtube.com/youtubei/v1/{ep}?prettyPrint=false"
YTM_CLIENT = {"clientName": "WEB_REMIX", "clientVersion": "1.20241211.07.00"}
# A few stable public pages: a song (menus, up next), a search (shelf
# and filter names), home (chips, shelf menus), an artist and an album
# found through the search.
YTM_VIDEO = "JWW8KK8kd1I"
YTM_QUERY = "Coldplay"


# ---------------------------------------------------------------- fetch


def fetch(url: str, body: dict | None = None) -> bytes:
    key = hashlib.sha256((url + json.dumps(body, sort_keys=True)).encode()).hexdigest()[:24]
    path = CACHE / key
    if path.exists():
        return path.read_bytes()
    headers = {"User-Agent": "yutu-mux-i18n-check"}
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
        headers["Origin"] = "https://music.youtube.com"
    req = urllib.request.Request(url, data=data, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            raw = resp.read()
    except Exception as err:  # noqa: BLE001 - a missing source is reported, not fatal
        print(f"  ! {url}: {err}", file=sys.stderr)
        return b""
    CACHE.mkdir(parents=True, exist_ok=True)
    path.write_bytes(raw)
    return raw


# ------------------------------------------------------------ normalize


def norm(s: str) -> str:
    s = unicodedata.normalize("NFKC", s)
    s = re.sub(r"\(_?[A-Za-z0-9]\)", "", s)  # ja/zh/ko accelerators "(_C)"
    s = s.replace("_", "").replace("&", "")
    s = s.replace("’", "'").replace("‘", "'").replace("“", '"').replace("”", '"')
    s = s.replace("«", '"').replace("»", '"').replace("„", '"').replace("「", '"').replace("」", '"')
    s = s.replace(" ", " ").replace(" ", " ")
    s = re.sub(r"\s+", " ", s).strip()
    s = re.sub(r"(…|\.\.\.|:|：|\.|。)$", "", s).strip()
    return s.casefold()


# -------------------------------------------------------------- catalogs


def read_ftl(lang: str) -> dict[str, str]:
    """`key = value` lines; indented lines (plural selector variants)
    join their message, so selector messages read as `{ $n -> ... }`."""
    out: dict[str, str] = {}
    last = None
    for line in (LOCALES / lang / "app.ftl").read_text(encoding="utf-8").splitlines():
        if line.startswith(" ") and last:
            out[last] = (out[last] + " " + line.strip()).strip()
            continue
        if not line or line.startswith("#"):
            continue
        if " = " in line:
            key, value = line.split(" = ", 1)
        elif line.rstrip().endswith(" ="):
            key, value = line.rstrip()[:-2], ""
        else:
            continue
        last = key.strip()
        out[last] = value.strip()
    return out


# ------------------------------------------------------------- references


def parse_po(text: str) -> dict[str, str]:
    pairs: dict[str, str] = {}
    entries = text.split("\n\n")
    for entry in entries:
        if "#, fuzzy" in entry:
            continue
        msgid = re.search(r'^msgid ((?:".*"\n?)+)', entry, re.M)
        msgstr = re.search(r'^msgstr ((?:".*"\n?)+)', entry, re.M)
        if not msgid or not msgstr or "msgid_plural" in entry:
            continue

        def join(block: str) -> str:
            parts = re.findall(r'"((?:[^"\\]|\\.)*)"', block)
            return "".join(parts).encode("utf-8").decode("unicode_escape").encode("latin-1").decode("utf-8")

        try:
            en, tr = join(msgid.group(1)), join(msgstr.group(1))
        except (UnicodeDecodeError, UnicodeEncodeError):
            continue
        if en and tr and len(en) < 80:
            pairs.setdefault(norm(en), tr)
    return pairs


def gnome_refs(po: str) -> dict[str, dict[str, str]]:
    """English (normalized) -> {project: translation}."""
    refs: dict[str, dict[str, str]] = {}
    for project, url in GNOME_PROJECTS.items():
        raw = fetch(url.format(po=po))
        if not raw:
            continue
        for en, tr in parse_po(raw.decode("utf-8", "replace")).items():
            refs.setdefault(en, {})[f"GNOME {project}"] = tr
    return refs


def ytm_post(ep: str, hl: str, extra: dict) -> dict:
    body = {"context": {"client": {**YTM_CLIENT, "hl": hl, "gl": "US"}}, **extra}
    raw = fetch(YTM.format(ep=ep), body)
    return json.loads(raw) if raw else {}


def first_browse_id(doc, prefix: str) -> str | None:
    if isinstance(doc, dict):
        bid = doc.get("browseId")
        if isinstance(bid, str) and bid.startswith(prefix):
            return bid
        for v in doc.values():
            hit = first_browse_id(v, prefix)
            if hit:
                return hit
    elif isinstance(doc, list):
        for v in doc:
            hit = first_browse_id(v, prefix)
            if hit:
                return hit
    return None


def texts_by_path(doc, path=(), out=None) -> dict[tuple, str]:
    if out is None:
        out = {}
    if isinstance(doc, dict):
        for k, v in doc.items():
            if k in ("text", "simpleText") and isinstance(v, str):
                out[path + (k,)] = v
            elif k in ("trackingParams", "clickTrackingParams"):
                continue
            else:
                texts_by_path(v, path + (k,), out)
    elif isinstance(doc, list):
        for i, v in enumerate(doc):
            texts_by_path(v, path + (i,), out)
    return out


YTM_PAIRS: dict[str, list[tuple[str, str]]] = {}


def ytm_refs(hl: str) -> dict[str, str]:
    """English label (normalized) -> YouTube Music's label in `hl`."""
    search = ytm_post("search", "en", {"query": YTM_QUERY})
    requests = [
        ("next", {"videoId": YTM_VIDEO}),
        ("search", {"query": YTM_QUERY}),
        ("browse", {"browseId": "FEmusic_home"}),
        ("browse", {"browseId": "FEmusic_explore"}),
    ]
    artist = first_browse_id(search, "UC")
    album = first_browse_id(search, "MPRE")
    if artist:
        requests.append(("browse", {"browseId": artist}))
    if album:
        requests.append(("browse", {"browseId": album}))
    votes: dict[str, dict[str, int]] = {}
    for ep, extra in requests:
        en = texts_by_path(ytm_post(ep, "en", extra))
        xx = texts_by_path(ytm_post(ep, hl, extra))
        for path, en_text in en.items():
            tr = xx.get(path)
            if tr and len(en_text) < 60 and is_ui_label(path):
                votes.setdefault(norm(en_text), {}).setdefault(tr, 0)
                votes[norm(en_text)][tr] += 1
    # Only unanimous pairings count: a label seen with two different
    # translations means the two answers' layouts drifted there.
    unanimous = {en: next(iter(c)) for en, c in votes.items() if len(c) == 1}
    YTM_PAIRS[hl] = sorted((en, tr) for en, tr in unanimous.items() if norm(tr) != en)
    return unanimous


CONTENT_RENDERERS = (
    "musicTwoRowItemRenderer",
    "musicResponsiveListItemRenderer",
    "musicCardShelfRenderer",
    "playlistPanelVideoRenderer",
    "musicResponsiveHeaderRenderer",
    "musicImmersiveHeaderRenderer",
)


def is_ui_label(path: tuple) -> bool:
    """Skip song, album and artist names: inside a content row only its
    menu and buttons are app chrome."""
    keys = [p for p in path if isinstance(p, str)]
    if any(k in ("subtitle", "straplineTextOne", "description", "secondSubtitle") for k in keys):
        return False
    if any(k in CONTENT_RENDERERS for k in keys):
        return any("menu" in k.lower() or "button" in k.lower() for k in keys)
    return True


def cldr(loc: str) -> dict:
    def get(pkg: str, file: str) -> dict:
        raw = fetch(f"{CLDR}/{pkg}/main/{loc}/{file}")
        return json.loads(raw)["main"][loc] if raw else {}

    greg = get("cldr-dates-full", "ca-gregorian.json").get("dates", {}).get("calendars", {}).get("gregorian", {})
    fields = get("cldr-dates-full", "dateFields.json").get("dates", {}).get("fields", {})
    names = get("cldr-localenames-full", "languages.json").get("localeDisplayNames", {}).get("languages", {})
    return {
        "format": greg.get("months", {}).get("format", {}).get("wide", {}),
        "standalone": greg.get("months", {}).get("stand-alone", {}).get("wide", {}),
        "yMMMM": greg.get("dateTimeFormats", {}).get("availableFormats", {}).get("yMMMM"),
        "today": fields.get("day", {}).get("relative-type-0"),
        "yesterday": fields.get("day", {}).get("relative-type--1"),
        "this-week": fields.get("week", {}).get("relative-type-0"),
        "last-week": fields.get("week", {}).get("relative-type--1"),
        "this-month": fields.get("month", {}).get("relative-type-0"),
        "self-name": names.get(loc),
    }


def render_cldr_pattern(pattern: str, month_format: str, month_standalone: str, year: int, month: int = 9) -> str:
    out, i = [], 0
    while i < len(pattern):
        c = pattern[i]
        if c == "'":
            j = pattern.index("'", i + 1)
            out.append(pattern[i + 1 : j] or "'")
            i = j + 1
            continue
        run = re.match(rf"{re.escape(c)}+", pattern[i:]).group(0)
        if c == "M" and len(run) >= 3:
            out.append(month_format)
        elif c == "L" and len(run) >= 3:
            out.append(month_standalone)
        elif c in "ML":
            out.append(str(month).zfill(len(run)))
        elif c == "y":
            out.append(str(year))
        else:
            out.append(run)
        i += len(run)
    return "".join(out)


# ----------------------------------------------------------------- checks


def ftl_render(value: str, **args: str) -> str:
    return re.sub(r"\{ \$(\w+) \}", lambda m: args.get(m.group(1), m.group(0)), value)


def same_ui_word(ours: str, ref: str) -> bool:
    """UI headers capitalize what CLDR writes in running text."""
    return norm(ours) == norm(ref)


def check_cldr(lang: str, tr: dict[str, str], data: dict) -> list[tuple[str, str, str, bool]]:
    rows = []
    pattern = data.get("yMMMM") or ""
    uses_standalone = "LLL" in pattern
    textual = "MMM" in pattern or "LLL" in pattern
    months = data["standalone"] if uses_standalone else data["format"]
    # A textual pattern names the month: month-N must be that CLDR
    # name. A numeric one (ja/zh/ko `y年M月`) only fixes the rendered
    # date, checked below for every month.
    if textual:
        for m in range(1, 13):
            ref = months.get(str(m))
            if ref:
                rows.append((f"month-{m}", tr.get(f"month-{m}", ""), ref, tr.get(f"month-{m}") == ref))
    if pattern and "history-older" in tr:
        for m in range(1, 13):
            ours = ftl_render(tr["history-older"], month=tr.get(f"month-{m}", ""), year="2026")
            ref = render_cldr_pattern(
                pattern, data["format"].get(str(m), ""), data["standalone"].get(str(m), ""), 2026, m
            )
            rows.append((f"history-older (month {m}, 2026)", ours, ref, norm(ours) == norm(ref)))
    for key, field in [
        ("history-today", "today"),
        ("history-yesterday", "yesterday"),
        ("history-this-week", "this-week"),
        ("history-last-week", "last-week"),
        ("history-this-month", "this-month"),
    ]:
        if data.get(field):
            rows.append((key, tr.get(key, ""), data[field], same_ui_word(tr.get(key, ""), data[field])))
    return rows


def check_terms(en: dict[str, str], tr: dict[str, str], refs: dict[str, dict[str, str]]):
    matched, differs, unchecked = [], [], []
    for key, en_value in en.items():
        if key not in tr:
            continue
        sources = refs.get(norm(en_value))
        if not sources or "{" in en_value:
            unchecked.append(key)
            continue
        ours = norm(tr[key])
        agree = [src for src, value in sources.items() if norm(value) == ours]
        if agree:
            matched.append((key, en_value, tr[key], agree))
        else:
            differs.append((key, en_value, tr[key], sources))
    return matched, differs, unchecked


def references(lang: str) -> tuple[dict[str, dict[str, str]], dict]:
    hl, loc, po = LANGS[lang]
    refs: dict[str, dict[str, str]] = {}
    for en, value in ytm_refs(hl).items():
        refs.setdefault(en, {})["YouTube Music"] = value
    for en, by_src in gnome_refs(po).items():
        refs.setdefault(en, {}).update(by_src)
    return refs, cldr(loc)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("langs", nargs="+", help="catalog dirs (fr, zh-CN, ...) or 'all'")
    ap.add_argument("--glossary", action="store_true", help="print reference pairs for translators")
    ap.add_argument("--report", help="write a Markdown report here")
    ap.add_argument("--verbose", action="store_true", help="list matches too")
    args = ap.parse_args()
    langs = sorted(LANGS) if args.langs == ["all"] else args.langs
    en = read_ftl("en")
    md = ["# Translation check", ""]
    hard_fail = False
    for lang in langs:
        if lang not in LANGS:
            print(f"unknown language {lang}", file=sys.stderr)
            return 2
        refs, data = references(lang)
        if args.glossary:
            print(f"# {lang}: reference translations for app.ftl strings")
            print(f"# CLDR: self-name={data['self-name']!r} yMMMM={data['yMMMM']!r}")
            print(f"#   months(format)={list(data['format'].values())}")
            print(f"#   months(standalone)={list(data['standalone'].values())}")
            print(
                f"#   today={data['today']!r} yesterday={data['yesterday']!r} "
                f"this-week={data['this-week']!r} last-week={data['last-week']!r} this-month={data['this-month']!r}"
            )
            for key, value in en.items():
                sources = refs.get(norm(value))
                if sources and "{" not in value:
                    shown = "; ".join(f"{s}: {t}" for s, t in sources.items())
                    print(f"{key} = {value}  =>  {shown}")
            print(f"# YouTube Music's own vocabulary in {lang} (English label => label), for wording:")
            for en_label, label in YTM_PAIRS.get(LANGS[lang][0], []):
                print(f"#   {en_label} => {label}")
            continue
        path = LOCALES / lang / "app.ftl"
        if not path.exists():
            print(f"{lang}: no catalog yet")
            continue
        tr = read_ftl(lang)
        cldr_rows = check_cldr(lang, tr, data)
        matched, differs, unchecked = check_terms(en, tr, refs)
        cldr_ok = sum(1 for r in cldr_rows if r[3])
        print(
            f"{lang}: CLDR {cldr_ok}/{len(cldr_rows)} · terms match {len(matched)}, "
            f"differ {len(differs)}, unchecked {len(unchecked)} of {len(en)}"
            f" · self-name {data['self-name']!r}"
        )
        md += [
            f"## {lang}",
            "",
            f"- CLDR facts: {cldr_ok}/{len(cldr_rows)} exact",
            f"- Terms confirmed by a source: {len(matched)}",
            f"- Terms that differ from every source: {len(differs)}",
            f"- No reference found (sentences, app-specific): {len(unchecked)}",
            f"- Language name (CLDR): {data['self-name']}",
            "",
        ]
        for key, ours, ref, ok in cldr_rows:
            if not ok:
                hard_fail = True
                print(f"  CLDR  {key}: ours {ours!r} vs CLDR {ref!r}")
                md.append(f"- CLDR mismatch `{key}`: `{ours}` vs CLDR `{ref}`")
        for key, en_value, ours, sources in differs:
            shown = "; ".join(f"{s}: {t}" for s, t in sources.items())
            print(f"  DIFF  {key} ({en_value!r}): ours {ours!r} | {shown}")
            md.append(f"- differs `{key}` ({en_value}): ours `{ours}` · {shown}")
        if args.verbose:
            for key, en_value, ours, agree in matched:
                print(f"  OK    {key} ({en_value!r}) = {ours!r} [{', '.join(agree)}]")
        md.append("")
    if args.report:
        Path(args.report).write_text("\n".join(md) + "\n", encoding="utf-8")
    return 1 if hard_fail else 0


if __name__ == "__main__":
    sys.exit(main())
