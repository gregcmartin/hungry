"""Find a restaurant's own listed price for a dish via web search + page parsing."""

from __future__ import annotations

import re
import urllib.parse
from typing import Any

from ..browser import BrowserSession, log
from ..util import (
    clean_text,
    domain_of,
    get_first,
    name_similarity,
    parse_money_field,
    parse_price_text,
    tokens,
    walk_json,
)

AGGREGATORS = (
    "ubereats.com",
    "doordash.com",
    "grubhub.com",
    "postmates.com",
    "yelp.com",
    "reddit.com",
    "tripadvisor.com",
    "facebook.com",
    "instagram.com",
    "opentable.com",
    "seamless.com",
    "slicelife.com",
    "menupix.com",
    "zmenu.com",
    "allmenus.com",
    "sirved.com",
    "restaurantji.com",
    "mapquest.com",
    "foursquare.com",
    "yellowpages.com",
    "chownow.com",
    "toasttab.com",
    "clover.com",
    "square.site",
    "wikipedia.org",
    "tiktok.com",
    "twitter.com",
    "x.com",
)

STOPWORDS = {
    "with",
    "and",
    "the",
    "for",
    "from",
    "our",
    "your",
    "large",
    "small",
    "medium",
    "order",
    "plate",
    "bowl",
    "combo",
    "classic",
    "house",
    "special",
    "deluxe",
    "style",
    "fresh",
}


def _is_aggregator(url: str) -> bool:
    domain = domain_of(url)
    return any(domain == blocked or domain.endswith("." + blocked) for blocked in AGGREGATORS)


def _dish_tokens(dish: str) -> list[str]:
    candidates = sorted(tokens(dish) - STOPWORDS, key=len, reverse=True)
    return candidates or list(tokens(dish))


def _nearest_price(text: str, anchor_start: int, anchor_end: int) -> tuple[float, int] | None:
    window = text[max(0, anchor_start - 120) : min(len(text), anchor_end + 140)]
    offset = max(0, anchor_start - 120)
    best: tuple[float, int] | None = None
    for match in re.finditer(r"\$\s*(\d{1,3}(?:,\d{3})*(?:\.\d{2})?|\d+(?:\.\d{2})?)", window):
        try:
            price = round(float(match.group(1).replace(",", "")), 2)
        except ValueError:
            continue
        if not (1.0 <= price <= 200.0):
            continue
        position = offset + match.start()
        distance = 0
        if position < anchor_start:
            distance = anchor_start - position
        elif position > anchor_end:
            distance = position - anchor_end
        if best is None or distance < best[1]:
            best = (price, distance)
    return best


def extract_price_mentions(text: str, dish: str, limit: int = 6) -> list[dict[str, Any]]:
    """Find prices mentioned near a dish name in page text.

    Entries carry a ``match`` marker: "full" when the complete dish name is
    near the price, "token" when only an individual word from the dish was.
    Only "full" matches are strong enough for an automatic price guess.
    """
    text = clean_text(text)
    if not text:
        return []
    lowered = text.lower()
    dish_clean = clean_text(dish).lower()
    mentions: list[dict[str, Any]] = []
    seen: set[tuple[float, str]] = set()

    def add_from(anchor_start: int, anchor_end: int, match_kind: str) -> None:
        nearest = _nearest_price(text, anchor_start, anchor_end)
        if nearest is None:
            return
        price, distance = nearest
        if distance > 120:
            return
        snippet = clean_text(
            text[max(0, anchor_start - 70) : min(len(text), anchor_end + 110)]
        )
        marker = (price, snippet[:70].lower())
        if marker in seen:
            return
        seen.add(marker)
        mentions.append(
            {"price": price, "snippet": snippet[:240], "distance": distance, "match": match_kind}
        )

    if dish_clean:
        start = 0
        while len(mentions) < limit:
            index = lowered.find(dish_clean, start)
            if index < 0:
                break
            add_from(index, index + len(dish_clean), "full")
            start = index + len(dish_clean)

    if len(mentions) < 2:
        for token in _dish_tokens(dish)[:2]:
            if len(token) < 4:
                continue
            for match in list(re.finditer(r"\b" + re.escape(token) + r"\b", lowered))[:4]:
                add_from(match.start(), match.end(), "token")
                if len(mentions) >= limit:
                    break
            if len(mentions) >= limit:
                break

    mentions.sort(key=lambda entry: (0 if entry["match"] == "full" else 1, entry["distance"]))
    return [
        {"price": entry["price"], "snippet": entry["snippet"], "match": entry["match"]}
        for entry in mentions[:limit]
    ]


def _structured_prices(blobs: list[Any], dish: str) -> list[float]:
    prices: list[float] = []
    for blob in blobs:
        for obj in walk_json(blob):
            name = clean_text(get_first(obj, ("name", "title", "itemName")))
            if not name or name_similarity(name, dish) < 0.5:
                continue
            price = parse_money_field(
                get_first(obj, ("price", "offers", "priceSpecification", "priceRange", "amount"))
            )
            if price is not None and 1.0 <= price <= 200.0:
                prices.append(round(price, 2))
    return prices


def _rank_results(results: list[dict[str, str]], restaurant: str) -> list[dict[str, str]]:
    restaurant_tokens = tokens(restaurant)

    def score(result: dict[str, str]) -> float:
        url = result.get("url", "")
        if _is_aggregator(url):
            return -100.0
        domain = domain_of(url)
        points = 0.0
        if restaurant_tokens & tokens(domain):
            points += 3.0
        title = result.get("title", "").lower()
        path = url.lower()
        if "menu" in title or "menu" in path:
            points += 2.0
        if "official" in title:
            points += 0.5
        if any(blocked in domain for blocked in ("facebook", "instagram", "tripadvisor")):
            points -= 3.0
        return points

    filtered = [result for result in results if not _is_aggregator(result.get("url", ""))]
    return sorted(filtered, key=score, reverse=True)


def _fetch_pdf_data(url: str) -> dict[str, Any] | None:
    """Download a PDF menu and extract its text."""
    try:
        from io import BytesIO

        import requests
        from pypdf import PdfReader

        response = requests.get(
            url,
            timeout=25,
            headers={
                "User-Agent": (
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36"
                )
            },
        )
        response.raise_for_status()
        reader = PdfReader(BytesIO(response.content))
        parts: list[str] = []
        for pdf_page in reader.pages[:15]:
            try:
                parts.append(pdf_page.extract_text() or "")
            except Exception:
                continue
        text = clean_text(" ".join(parts))
        if not text:
            return None
        filename = urllib.parse.urlparse(url).path.rstrip("/").split("/")[-1] or "menu.pdf"
        return {"url": url, "title": filename, "text": text[:40_000], "blobs": []}
    except Exception as exc:
        log(f"pdf fetch failed {url}: {exc}")
        return None


def _fetch_page_data(
    session: BrowserSession,
    url: str,
    lat: float | None,
    lng: float | None,
) -> dict[str, Any]:
    if urllib.parse.urlparse(url).path.lower().endswith(".pdf"):
        data = _fetch_pdf_data(url)
        if data is None:
            raise RuntimeError("could not extract text from PDF menu")
        return data
    with session.page(lat, lng) as page:
        session.goto(page, url, settle_ms=2_000)
        try:
            page.evaluate("() => window.scrollTo(0, document.body.scrollHeight)")
            page.wait_for_timeout(700)
        except Exception:
            pass
        final_url = page.url or url
        title = session.page_title(page)
        text = session.page_text(page)
        blobs = session.json_blobs(page)
        return {"url": final_url, "title": title, "text": text[:40_000], "blobs": blobs}


def check(
    session: BrowserSession,
    restaurant: str,
    dish: str,
    location: str,
    lat: float | None = None,
    lng: float | None = None,
) -> dict[str, Any]:
    queries = [
        f'"{restaurant}" "{dish}" menu price',
        f'"{restaurant}" menu {location}',
    ]
    candidates: list[dict[str, str]] = []
    for query in queries:
        with session.web_search(query, lat, lng) as results:
            for result in _rank_results(results, restaurant)[:4]:
                if not any(existing["url"] == result["url"] for existing in candidates):
                    candidates.append(result)
        if len(candidates) >= 4:
            break

    best: dict[str, Any] | None = None
    for candidate in candidates[:3]:
        if _is_aggregator(candidate["url"]):
            continue
        try:
            page_data = _fetch_page_data(session, candidate["url"], lat, lng)
        except Exception as exc:
            log(f"actual_price fetch failed {candidate['url']}: {exc}")
            continue
        if _is_aggregator(page_data["url"]):
            continue
        structured = _structured_prices(page_data["blobs"], dish)
        mentions = extract_price_mentions(page_data["text"], dish)
        if structured:
            for price in structured:
                mentions.insert(
                    0,
                    {
                        "price": price,
                        "snippet": "Structured menu data on the restaurant page.",
                        "match": "full",
                    },
                )
            mentions = mentions[:6]
        full_mentions = [m for m in mentions if m.get("match") == "full"]
        guess: float | None = None
        if structured:
            guess = max(set(structured), key=structured.count)
        elif full_mentions:
            guess = full_mentions[0]["price"]
        result = {
            "actual_price_guess": guess,
            "source_url": page_data["url"],
            "source_title": page_data["title"],
            "price_mentions": mentions[:5],
            "note": None,
        }
        if guess is not None and (best is None or best.get("actual_price_guess") is None):
            best = result
        elif best is None:
            best = result
        if best and best.get("actual_price_guess") is not None:
            break

    if best is None:
        return {
            "actual_price_guess": None,
            "source_url": None,
            "source_title": None,
            "price_mentions": [],
            "note": "No non-aggregator restaurant page could be fetched for price verification.",
        }
    if best.get("actual_price_guess") is None:
        mentions = best.get("price_mentions") or []
        best["price_mentions"] = [
            {"price": m["price"], "snippet": m["snippet"]} for m in mentions[:5]
        ]
        if mentions:
            best["note"] = (
                "Only partial dish-name matches were found on the restaurant page; "
                "review the evidence snippets before passing an actual_price."
            )
        else:
            best["note"] = "Fetched a possible restaurant page but no price near the dish name was found."
    log(
        f"actual_price '{restaurant}' / '{dish}' -> guess={best.get('actual_price_guess')} "
        f"mentions={len(best.get('price_mentions') or [])}"
    )
    return best
