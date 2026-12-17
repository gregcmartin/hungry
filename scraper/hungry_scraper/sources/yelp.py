"""Yelp business + review scraper."""

from __future__ import annotations

import re
import urllib.parse
from typing import Any

from ..browser import BrowserSession, log
from ..util import (
    clean_text,
    get_first,
    name_similarity,
    parse_count,
    parse_rating,
    walk_json,
)

YELP = "https://www.yelp.com"


def _biz_url(obj: dict[str, Any]) -> str:
    url = get_first(obj, ("url", "bizUrl", "businessUrl", "href"))
    if isinstance(url, str) and url.strip():
        url = url.strip()
        if url.startswith("http"):
            return url
        if url.startswith("/biz/"):
            return YELP + url
    alias = get_first(obj, ("alias", "bizAlias", "slug", "encryptedBusinessId"))
    if isinstance(alias, str) and alias.strip() and "/" not in alias:
        return f"{YELP}/biz/{alias.strip()}"
    return ""


def _extract_business(obj: dict[str, Any]) -> tuple[float, dict[str, Any]] | None:
    if any(key in obj for key in ("comment", "reviewText")):
        return None
    name = clean_text(get_first(obj, ("name", "businessName", "title")))
    if not (2 <= len(name) <= 100):
        return None
    rating = parse_rating(
        get_first(obj, ("rating", "aggregateRating", "ratingValue", "stars", "averageRating"))
    )
    review_count = parse_count(
        get_first(obj, ("reviewCount", "review_count", "numReviews", "reviewCountShort"))
    )
    url = _biz_url(obj)
    if rating is None and not url.startswith(f"{YELP}/biz/"):
        return None
    if review_count is None and not url.startswith(f"{YELP}/biz/"):
        return None
    price = clean_text(get_first(obj, ("price", "priceRange", "priceCategory")) or "")
    if not re.fullmatch(r"\${1,4}", price):
        price = ""
    categories_value = get_first(obj, ("categories", "cuisines"))
    categories: list[str] = []
    if isinstance(categories_value, list):
        for category in categories_value:
            if isinstance(category, str):
                categories.append(clean_text(category))
            elif isinstance(category, dict):
                title = get_first(category, ("title", "name"))
                if isinstance(title, str):
                    categories.append(clean_text(title))
    score = 0.0
    if url.startswith(f"{YELP}/biz/"):
        score += 3
    if rating is not None:
        score += 2
    if review_count is not None and review_count > 0:
        score += 1
    if price:
        score += 1
    if categories:
        score += 1
    if score < 3:
        return None
    return score, {
        "name": name,
        "rating": rating,
        "review_count": review_count,
        "price": price or None,
        "url": url,
        "categories": categories[:5],
    }


def _dom_businesses(page: Any) -> list[dict[str, Any]]:
    try:
        raw = page.evaluate(
            """() => {
                const out = [];
                const seen = new Set();
                for (const a of document.querySelectorAll('a[href*="/biz/"]')) {
                    const href = (a.href || '').split('?')[0];
                    if (!href || seen.has(href)) continue;
                    const linkText = (a.innerText || '').trim();
                    if (!linkText || linkText.toLowerCase() === 'more') continue;
                    const card = a.closest('[data-testid="mobile-list-item"], li, article, section');
                    seen.add(href);
                    out.push({href, linkText, text: (card ? (card.innerText || '') : '').slice(0, 700)});
                    if (out.length >= 30) break;
                }
                return out;
            }"""
        )
    except Exception:
        raw = []
    businesses: list[dict[str, Any]] = []
    for entry in raw or []:
        href = clean_text(entry.get("href"))
        name = clean_text(entry.get("linkText"))
        text = clean_text(entry.get("text"))
        if not href or not name or not (2 <= len(name) <= 100):
            continue
        rating_match = re.search(r"\b([1-5]\.\d)\b", text)
        count_match = re.search(r"\(([\d.,]+[kKmM]?\+?)\s*reviews?\)", text) or re.search(
            r"\(([\d,]+)\)", text
        )
        price_match = re.search(r"(\${1,4})", text)
        businesses.append(
            {
                "name": name,
                "rating": round(float(rating_match.group(1)), 2) if rating_match else None,
                "review_count": parse_count(count_match.group(1)) if count_match else None,
                "price": price_match.group(1) if price_match else None,
                "url": href,
                "categories": [],
            }
        )
    return businesses


def _parse_businesses(blobs: list[Any]) -> list[tuple[float, dict[str, Any]]]:
    found: list[tuple[float, dict[str, Any]]] = []
    for blob in blobs:
        for obj in walk_json(blob):
            extracted = _extract_business(obj)
            if extracted is not None:
                found.append(extracted)
    return found


def _extract_reviews_from_blobs(blobs: list[Any]) -> list[dict[str, Any]]:
    reviews: list[dict[str, Any]] = []
    seen: set[str] = set()
    for blob in blobs:
        for obj in walk_json(blob):
            text = clean_text(
                get_first(obj, ("comment", "reviewText", "text", "reviewBody", "body"))
            )
            if not (40 <= len(text) <= 2000):
                continue
            if any(token in text.lower() for token in ("cookie", "javascript", "sign in to")):
                continue
            rating = parse_rating(get_first(obj, ("rating", "stars", "ratingValue")))
            if rating is None and not any(key in obj for key in ("review", "comment", "reviewText")):
                continue
            author = ""
            for key in ("author", "user", "reviewer", "authorName"):
                value = obj.get(key)
                if isinstance(value, str):
                    author = clean_text(value)
                    break
                if isinstance(value, dict):
                    name = get_first(value, ("name", "displayName", "markupName"))
                    if isinstance(name, str):
                        author = clean_text(name)
                        break
            marker = text[:80].lower()
            if marker in seen:
                continue
            seen.add(marker)
            reviews.append(
                {
                    "text": text[:700],
                    "score": rating,
                    "author": author or None,
                    "url": _biz_url(obj) or None,
                }
            )
            if len(reviews) >= 8:
                return reviews
    return reviews


def _dom_reviews(page: Any) -> list[dict[str, Any]]:
    try:
        raw = page.evaluate(
            """() => {
                const out = [];
                const seen = new Set();
                for (const p of document.querySelectorAll('p[class*="comment__"], p[id*="review"], [data-testid="review-text"]')) {
                    const text = (p.innerText || '').trim();
                    if (text.length < 40 || text.length > 1500) continue;
                    const key = text.slice(0, 60);
                    if (seen.has(key)) continue;
                    seen.add(key);
                    const li = p.closest('li, [data-testid*="review"], div[class*="review"]');
                    let score = null;
                    let author = null;
                    if (li) {
                        const aria = li.querySelector('[aria-label*="star rating"]');
                        if (aria) {
                            const m = (aria.getAttribute('aria-label') || '').match(/([1-5](?:\\.\\d)?)[ -]?star/);
                            if (m) score = parseFloat(m[1]);
                        }
                        const lines = (li.innerText || '').split('\\n').map(x => x.trim()).filter(Boolean);
                        if (lines.length) author = lines[0].slice(0, 60);
                    }
                    out.push({text: text.slice(0, 700), score, author});
                    if (out.length >= 8) break;
                }
                return out;
            }"""
        )
    except Exception:
        raw = []
    reviews: list[dict[str, Any]] = []
    for entry in raw or []:
        text = clean_text(entry.get("text"))
        if len(text) < 40:
            continue
        reviews.append(
            {
                "text": text[:700],
                "score": entry.get("score"),
                "author": clean_text(entry.get("author")) or None,
                "url": None,
            }
        )
    return reviews


def _aggregate_from_blobs(blobs: list[Any]) -> tuple[float | None, int | None]:
    rating = None
    count = None
    for blob in blobs:
        for obj in walk_json(blob):
            agg = obj.get("aggregateRating") if isinstance(obj, dict) else None
            if isinstance(agg, dict):
                if rating is None:
                    rating = parse_rating(agg.get("ratingValue") or agg.get("rating"))
                if count is None:
                    count = parse_count(agg.get("reviewCount") or agg.get("ratingCount"))
            if isinstance(obj, dict) and obj.get("__typename") in ("AggregateRating", "BusinessRating"):
                if rating is None:
                    rating = parse_rating(obj.get("ratingValue") or obj.get("rating"))
                if count is None:
                    count = parse_count(obj.get("reviewCount") or obj.get("ratingCount"))
    return rating, count


def _title_count(title: str) -> int | None:
    match = re.search(r"([\d,]+)\s+Reviews", title or "", re.I)
    if match:
        return parse_count(match.group(1))
    return None


def _merge_businesses(businesses: list[dict[str, Any]]) -> list[dict[str, Any]]:
    merged: list[dict[str, Any]] = []
    for biz in businesses:
        match = None
        for existing in merged:
            same_url = (
                existing.get("url")
                and biz.get("url")
                and existing["url"].split("?")[0] == biz["url"].split("?")[0]
            )
            missing_url = (not existing.get("url") or not biz.get("url")) and name_similarity(
                existing["name"], biz["name"]
            ) >= 0.9
            if same_url or missing_url:
                match = existing
                break
        if match is None:
            merged.append(dict(biz))
            continue
        for key, value in biz.items():
            if match.get(key) in (None, "", [], {}) and value not in (None, "", [], {}):
                match[key] = value
    return merged


def _pick_business(
    session: BrowserSession,
    restaurant: str,
    location: str,
    lat: float | None,
    lng: float | None,
) -> tuple[dict[str, Any] | None, str | None]:
    url = (
        f"{YELP}/search?"
        + urllib.parse.urlencode({"find_desc": restaurant, "find_loc": location})
    )
    with session.page(lat, lng) as page:
        session.goto(page, url, settle_ms=600)
        # Yelp first serves a "Verifying the device..." challenge page; wait it out.
        try:
            page.wait_for_selector('a[href*="/biz/"]', timeout=25_000)
        except Exception:
            log("yelp search results did not appear before timeout")
        page.wait_for_timeout(800)
        blobs = session.json_blobs(page)
        scored = _parse_businesses(blobs)
        businesses = [biz for _score, biz in sorted(scored, key=lambda x: x[0], reverse=True)]
        businesses.extend(_dom_businesses(page))
        businesses = _merge_businesses(businesses)
        body = session.page_text(page).lower()
        if "verify you are human" in body or "unusual activity" in body:
            return None, "Yelp returned a bot check page; review data may be missing."
        if not businesses:
            return None, "No Yelp business results parsed."
        best = max(
            businesses,
            key=lambda biz: (name_similarity(biz["name"], restaurant), biz.get("rating") or 0.0),
        )
        similarity = name_similarity(best["name"], restaurant)
        if similarity < 0.2:
            return None, f"Closest Yelp result was '{best['name']}', not a confident match."
        return best, None


def search(
    session: BrowserSession,
    restaurant: str,
    location: str,
    lat: float | None = None,
    lng: float | None = None,
) -> dict[str, Any]:
    business, note = _pick_business(session, restaurant, location, lat, lng)
    if business is None:
        log(f"yelp '{restaurant}': {note}")
        return {
            "name": restaurant,
            "rating": None,
            "review_count": None,
            "price": None,
            "url": None,
            "reviews": [],
            "note": note,
        }
    biz_url = business.get("url") or ""
    rating = business.get("rating")
    review_count = business.get("review_count")
    reviews: list[dict[str, Any]] = []
    review_note = None
    if biz_url.startswith(f"{YELP}/biz/"):
        with session.page(lat, lng) as page:
            session.goto(page, biz_url, settle_ms=600)
            try:
                page.wait_for_function(
                    "() => { const t = (document.title || ''); const b = document.body ? document.body.innerText : ''; return b.length > 1500 && !t.startsWith('Loading') && !b.includes('Verifying the device'); }",
                    timeout=25_000,
                )
            except Exception:
                log("yelp business page did not finish loading before timeout")
            page.wait_for_timeout(1000)
            for _ in range(3):
                try:
                    page.evaluate("window.scrollBy(0, 1400)")
                except Exception:
                    break
                page.wait_for_timeout(700)
            blobs = session.json_blobs(page)
            agg_rating, agg_count = _aggregate_from_blobs(blobs)
            if rating is None:
                rating = agg_rating
            if review_count is None:
                review_count = agg_count
            if review_count is None:
                review_count = _title_count(session.page_title(page))
            reviews = _dom_reviews(page)
            if len(reviews) < 2:
                blob_reviews = _extract_reviews_from_blobs(blobs)
                seen = {review["text"][:80].lower() for review in reviews}
                for review in blob_reviews:
                    marker = review["text"][:80].lower()
                    if marker not in seen:
                        seen.add(marker)
                        reviews.append(review)
                reviews = reviews[:6]
            if not reviews:
                review_note = "Yelp business matched, but individual reviews could not be extracted."
    log(
        f"yelp '{restaurant}' -> {business['name']} rating={rating} "
        f"reviews_total={review_count} snippets={len(reviews)}"
    )
    return {
        "name": business["name"],
        "rating": rating,
        "review_count": review_count,
        "price": business["price"],
        "url": biz_url or None,
        "reviews": reviews[:6],
        "note": note or review_note,
    }
