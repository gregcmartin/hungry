"""Shared helpers for parsing scraped pages and JSON blobs."""

from __future__ import annotations

import html
import json
import math
import re
import urllib.parse
from typing import Any, Iterator

PRICE_RE = re.compile(r"\$\s*(\d{1,3}(?:,\d{3})*(?:\.\d{2})?|\d+(?:\.\d{2})?)")
RATING_RE = re.compile(r"\b([1-5](?:\.\d)?)\b")
COUNT_RE = re.compile(r"\((\d[\d,]*)\)")
ETA_RE = re.compile(r"(\d+)\s*(?:[–\-—to]+\s*(\d+))?\s*(?:min|mins|minutes)", re.I)


def clean_text(value: Any) -> str:
    if value is None:
        return ""
    text = html.unescape(str(value)).replace("\u00a0", " ")
    return re.sub(r"\s+", " ", text).strip()


def parse_number(value: Any) -> float | None:
    if isinstance(value, bool) or value is None:
        return None
    if isinstance(value, (int, float)):
        number = float(value)
        return number if math.isfinite(number) else None
    if isinstance(value, str):
        match = re.search(r"-?\d+(?:\.\d+)?", value.replace(",", ""))
        if match:
            try:
                return float(match.group(0))
            except ValueError:
                return None
    return None


def parse_price_text(value: Any) -> float | None:
    """Parse a dollar amount from display text ("$12.99", "Free", "$0.99 fee")."""
    if value is None or isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        number = float(value)
        return round(number, 2) if math.isfinite(number) and number >= 0 else None
    text = clean_text(value)
    if not text:
        return None
    if re.search(r"\bfree\b", text, re.I) and "$" not in text:
        return 0.0
    match = PRICE_RE.search(text)
    if not match:
        return None
    try:
        return round(float(match.group(1).replace(",", "")), 2)
    except ValueError:
        return None


def parse_money_field(value: Any) -> float | None:
    """Parse a price from a JSON value that may be a number, string, or money object."""
    if value is None or isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return round(float(value), 2)
    if isinstance(value, str):
        parsed = parse_price_text(value)
        if parsed is not None:
            return parsed
        try:
            return round(float(value.strip().replace(",", "")), 2)
        except ValueError:
            return None
    if isinstance(value, list):
        for item in value[:4]:
            parsed = parse_money_field(item)
            if parsed is not None:
                return parsed
        return None
    if isinstance(value, dict):
        for key in (
            "formattedAmount",
            "formatted",
            "formattedPrice",
            "display",
            "displayText",
            "text",
            "price",
            "value",
            "amount",
            "amountE5",
            "cents",
            "units",
        ):
            if key in value:
                nested = value[key]
                if key == "amountE5" and isinstance(nested, (int, float)):
                    return round(float(nested) / 100_000.0, 2)
                if key == "cents" and isinstance(nested, (int, float)):
                    return round(float(nested) / 100.0, 2)
                parsed = parse_money_field(nested)
                if parsed is not None:
                    return parsed
    return None


def parse_rating(value: Any) -> float | None:
    if isinstance(value, dict):
        for key in ("rating", "value", "averageRating", "ratingValue", "score", "statistic"):
            if key in value:
                parsed = parse_rating(value[key])
                if parsed is not None:
                    return parsed
        return None
    number = parse_number(value)
    if number is None:
        return None
    if 0 < number <= 5.0:
        return round(number, 2)
    if 5.0 < number <= 50.0:
        return round(number / 10.0, 2)
    return None


def parse_count(value: Any) -> int | None:
    if isinstance(value, dict):
        for key in ("reviewCount", "count", "total", "numberOfReviews"):
            if key in value:
                parsed = parse_count(value[key])
                if parsed is not None:
                    return parsed
        return None
    if isinstance(value, bool) or value is None:
        return None
    if isinstance(value, (int, float)):
        number = int(value)
        return number if number >= 0 else None
    text = clean_text(value)
    match = re.search(r"(\d[\d,]*(?:\.\d+)?)\s*([kKmM]?)", text)
    if not match:
        return None
    try:
        number = float(match.group(1).replace(",", ""))
    except ValueError:
        return None
    suffix = match.group(2).lower()
    if suffix == "k":
        number *= 1_000
    elif suffix == "m":
        number *= 1_000_000
    return int(round(number)) if number >= 0 else None


def parse_eta_minutes(value: Any) -> int | None:
    if isinstance(value, dict):
        for key in ("text", "etaRangeText", "range", "display", "value", "minutes"):
            if key in value:
                parsed = parse_eta_minutes(value[key])
                if parsed is not None:
                    return parsed
        return None
    if isinstance(value, (int, float)):
        number = int(value)
        return number if 0 < number < 300 else None
    text = clean_text(value)
    match = ETA_RE.search(text)
    if not match:
        return None
    low = int(match.group(1))
    high = int(match.group(2)) if match.group(2) else low
    if 0 < low < 300 and 0 < high < 300:
        return int(round((low + high) / 2))
    return None


def walk_json(obj: Any, limit: int = 400_000) -> Iterator[dict[str, Any]]:
    """Breadth-first walk yielding every dict inside a JSON structure."""
    stack: list[Any] = [obj]
    visited = 0
    while stack:
        current = stack.pop()
        visited += 1
        if visited > limit:
            break
        if isinstance(current, dict):
            yield current
            stack.extend(current.values())
        elif isinstance(current, list):
            stack.extend(current)


def get_first(mapping: dict[str, Any], keys: tuple[str, ...]) -> Any:
    for key in keys:
        value = mapping.get(key)
        if value is not None and value != "" and value != [] and value != {}:
            return value
    return None


def find_key_recursive(mapping: dict[str, Any], fragments: tuple[str, ...]) -> Any:
    """Find the first value whose key contains any fragment (case-insensitive)."""
    for key, value in mapping.items():
        lowered = key.lower()
        if any(fragment in lowered for fragment in fragments):
            if value not in (None, "", [], {}):
                return value
    for value in mapping.values():
        if isinstance(value, dict):
            found = find_key_recursive(value, fragments)
            if found is not None:
                return found
    return None


def parse_json_text(text: str) -> list[Any]:
    """Parse a script's text as JSON; supports JSON-LD arrays and concatenated objects."""
    text = (text or "").strip()
    if not text:
        return []
    parsed: list[Any] = []
    try:
        parsed.append(json.loads(text))
        return parsed
    except Exception:
        pass
    decoder = json.JSONDecoder()
    index = 0
    length = len(text)
    while index < length and len(parsed) < 20:
        while index < length and text[index] in " \t\r\n,;":
            index += 1
        if index >= length:
            break
        try:
            value, end = decoder.raw_decode(text, index)
            parsed.append(value)
            index = end
        except Exception:
            break
    return parsed


def tokens(text: str) -> set[str]:
    lowered = re.sub(r"['’`]", "", clean_text(text).lower())
    return {token for token in re.findall(r"[a-z0-9]+", lowered) if len(token) > 1}


def name_similarity(a: str, b: str) -> float:
    ta, tb = tokens(a), tokens(b)
    if not ta or not tb:
        return 0.0
    if " ".join(sorted(ta)) == " ".join(sorted(tb)):
        return 1.0
    intersection = len(ta & tb)
    union = len(ta | tb)
    return intersection / union if union else 0.0


def slugify(text: str) -> str:
    slug = re.sub(r"[^a-z0-9]+", "-", clean_text(text).lower()).strip("-")
    return slug or "item"


def domain_of(url: str) -> str:
    try:
        host = urllib.parse.urlparse(url).netloc.lower()
    except ValueError:
        return ""
    if host.startswith("www."):
        host = host[4:]
    return host


def decode_duckduckgo_url(href: str) -> str:
    if not href:
        return ""
    if href.startswith("//"):
        href = "https:" + href
    try:
        parsed = urllib.parse.urlparse(href)
    except ValueError:
        return href
    if "duckduckgo.com" in parsed.netloc and parsed.path.startswith("/l/"):
        query = urllib.parse.parse_qs(parsed.query)
        target = (query.get("uddg") or [""])[0]
        if target:
            return urllib.parse.unquote(target)
    return href


def dedupe_keep_order(items: list[Any], key) -> list[Any]:
    seen: set[Any] = set()
    out: list[Any] = []
    for item in items:
        marker = key(item)
        if marker in seen:
            continue
        seen.add(marker)
        out.append(item)
    return out
