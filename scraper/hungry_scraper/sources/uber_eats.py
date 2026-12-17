"""Uber Eats search + menu scrapers."""

from __future__ import annotations

import re
import urllib.parse
from typing import Any

from ..browser import BrowserSession, log, looks_like_bot_check
from ..util import (
    clean_text,
    dedupe_keep_order,
    find_key_recursive,
    get_first,
    name_similarity,
    parse_count,
    parse_eta_minutes,
    parse_money_field,
    parse_price_text,
    parse_rating,
    slugify,
    walk_json,
)

UBER = "https://www.ubereats.com"


def _money_from_keys(obj: dict[str, Any], keys: tuple[str, ...]) -> float | None:
    for key in keys:
        if key in obj:
            parsed = parse_money_field(obj[key])
            if parsed is not None:
                return parsed
    return None


def _cents_from_keys(obj: dict[str, Any], keys: tuple[str, ...]) -> float | None:
    for key in keys:
        value = obj.get(key)
        if isinstance(value, (int, float)) and 0 < value < 100_000:
            return round(float(value) / 100.0, 2)
    return None


def _text_from_any(value: Any) -> str:
    if isinstance(value, str):
        return clean_text(value)
    if isinstance(value, dict):
        for key in ("title", "text", "label", "description", "headline", "displayText", "name"):
            if key in value and isinstance(value[key], str):
                return clean_text(value[key])
    if isinstance(value, list):
        parts = [_text_from_any(item) for item in value[:3]]
        return " · ".join(part for part in parts if part)
    return ""


def _category_names(value: Any) -> list[str]:
    names: list[str] = []
    if isinstance(value, list):
        for item in value:
            if isinstance(item, str):
                names.append(clean_text(item))
            elif isinstance(item, dict):
                name = get_first(item, ("title", "name", "slug"))
                if isinstance(name, str):
                    names.append(clean_text(name))
    elif isinstance(value, dict):
        for item in value.values():
            names.extend(_category_names(item))
    return [name for name in names if name][:6]


def _store_url(obj: dict[str, Any], slug: str | None, uuid: str | None) -> str:
    for key in ("url", "storeUrl", "menuUrl", "href", "canonicalUrl", "actionUrl"):
        value = obj.get(key)
        if isinstance(value, str) and value.strip():
            if value.startswith("http"):
                return value
            if value.startswith("/"):
                return UBER + value
            if "/store/" in value:
                return f"{UBER}/{value.lstrip('/')}"
            if key in ("url", "storeUrl", "menuUrl", "href", "canonicalUrl") and " " not in value.strip():
                slug = slug or value.strip()
    if slug and slug.startswith("http"):
        return slug
    if slug and slug.startswith("/"):
        return UBER + slug
    if slug and "/store/" in slug:
        return f"{UBER}/{slug.lstrip('/')}"
    clean_slug = slug or ""
    if uuid and clean_slug:
        return f"{UBER}/store/{clean_slug}/{uuid}"
    if clean_slug:
        return f"{UBER}/store/{clean_slug}"
    if uuid:
        return f"{UBER}/store/{uuid}"
    return UBER


def _extract_store(obj: dict[str, Any]) -> tuple[float, dict[str, Any]] | None:
    typename = str(obj.get("__typename") or obj.get("type") or obj.get("kind") or "")
    name = clean_text(get_first(obj, ("title", "name", "storeName", "merchantName")))
    if not (2 <= len(name) <= 90):
        return None
    slug_raw = get_first(obj, ("slug", "storeSlug", "seoSlug", "urlSlug", "storeLink"))
    uuid_raw = get_first(obj, ("uuid", "storeUuid", "storeId", "storeID"))
    if isinstance(uuid_raw, (int, float)):
        uuid_raw = str(int(uuid_raw))
    slug = clean_text(slug_raw) if isinstance(slug_raw, str) else ""
    uuid = clean_text(uuid_raw) if isinstance(uuid_raw, str) else ""
    url = _store_url(obj, slug or None, uuid or None)
    has_store_url = "/store/" in url

    raw_rating = get_first(obj, ("rating", "averageRating", "storeRating", "ratingStatistic"))
    rating = parse_rating(raw_rating)
    review_count = parse_count(
        get_first(obj, ("reviewCount", "ratingCount", "numRatings", "reviewsCount"))
    )
    if review_count is None:
        review_count = parse_count(raw_rating)
    eta = parse_eta_minutes(
        get_first(
            obj,
            (
                "etaRange",
                "eta",
                "deliveryEtaRange",
                "deliveryEta",
                "quickETA",
                "etaText",
                "deliveryTime",
            ),
        )
    )
    delivery_fee = _money_from_keys(
        obj, ("deliveryFee", "deliveryFeeAmount", "deliveryCost")
    )
    if delivery_fee is None:
        formatted_fee = get_first(obj, ("deliveryFeeText", "deliveryFeeDisplay", "feeText"))
        if isinstance(formatted_fee, str):
            delivery_fee = parse_price_text(formatted_fee)
    promo = _text_from_any(
        get_first(
            obj,
            (
                "promo",
                "promotion",
                "offer",
                "offers",
                "badge",
                "badges",
                "deal",
                "deals",
                "displayBadge",
                "promotionText",
            ),
        )
    )
    price_bucket = clean_text(
        get_first(obj, ("priceBucket", "priceRange", "priceTier", "priceLevel")) or ""
    )
    categories = _category_names(get_first(obj, ("categories", "category", "cuisines", "tags")))

    score = 0.0
    if "store" in typename.lower() or "merchant" in typename.lower():
        score += 4
    if has_store_url:
        score += 3
    if slug and not has_store_url:
        score += 1
    if eta is not None:
        score += 2
    if delivery_fee is not None:
        score += 2
    if rating is not None and review_count is not None:
        score += 2
    elif rating is not None:
        score += 1
    if promo:
        score += 1
    if categories:
        score += 1
    if review_count is not None and review_count > 0:
        score += 1
    # Reject menu-item lookalikes: they have a price and no delivery/eta signal.
    if _money_from_keys(obj, ("price", "priceCents")) is not None and eta is None and delivery_fee is None:
        score -= 3
    if not (slug or uuid or has_store_url):
        return None
    if score < 3.0:
        return None

    restaurant = {
        "name": name,
        "url": url,
        "rating": rating,
        "review_count": review_count,
        "delivery_fee": delivery_fee,
        "eta_minutes": eta,
        "promo": promo or None,
        "price_bucket": price_bucket or None,
        "categories": categories,
    }
    return score, restaurant


def _parse_stores_from_blobs(blobs: list[Any]) -> list[tuple[float, dict[str, Any]]]:
    found: list[tuple[float, dict[str, Any]]] = []
    for blob in blobs:
        for obj in walk_json(blob):
            extracted = _extract_store(obj)
            if extracted is not None:
                found.append(extracted)
    return found


def _dom_stores(page: Any) -> list[dict[str, Any]]:
    try:
        raw = page.evaluate(
            """() => {
                const out = [];
                const seen = new Set();
                const add = (a, text) => {
                    if (!a || !a.href || seen.has(a.href)) return;
                    seen.add(a.href);
                    out.push({href: a.href, linkText: (a.innerText || '').trim(), text: (text || '').slice(0, 700)});
                };
                const cards = document.querySelectorAll('[data-testid="store-card"]');
                for (const el of cards) {
                    const a = el.matches('a[href*="/store/"]') ? el : el.querySelector('a[href*="/store/"]');
                    if (!a) continue;
                    const text = el.matches('a') ? ((el.closest('div, li, article') || el).innerText || '') : (el.innerText || '');
                    add(a, text);
                    if (out.length >= 48) break;
                }
                if (!out.length) {
                    for (const a of document.querySelectorAll('a[href*="/store/"]')) {
                        let el = a;
                        for (let i = 0; i < 6 && el; i++) {
                            const t = (el.innerText || '');
                            if (/\bmin\b/i.test(t) && t.length > 20) { add(a, t); break; }
                            el = el.parentElement;
                        }
                    }
                }
                return out;
            }"""
        )
    except Exception:
        raw = []
    stores: list[dict[str, Any]] = []
    for entry in raw or []:
        href = clean_text(entry.get("href"))
        raw_text = str(entry.get("text") or "")
        text = clean_text(raw_text)
        link_text = clean_text(entry.get("linkText"))
        if not href:
            continue
        name = link_text or ""
        if not name:
            # Use text before the rating/ETA section as the name.
            name = re.split(r"\s+\d(?:\.\d)?\s+\(", text, maxsplit=1)[0][:90].strip()
        if not name:
            continue
        rating_match = re.search(r"\b([1-5]\.\d)\b", text)
        count_match = re.search(r"\(([\d,]+)\+?\)", text)
        eta_match = re.search(r"(\d+)\s*(?:[–\-]\s*(\d+))?\s*min", text, re.I)
        fee_match = re.search(r"(Free|\$\s*\d+(?:\.\d{2})?)\s+delivery", text, re.I)
        eta = None
        if eta_match:
            low = int(eta_match.group(1))
            high = int(eta_match.group(2)) if eta_match.group(2) else low
            eta = int(round((low + high) / 2))
        name_norm = name.lower()
        promo = None
        for line in re.split(r"\n+|\s+\|\s+", raw_text):
            line_clean = clean_text(line)
            if not line_clean or line_clean.lower() == name_norm:
                continue
            if re.search(r"\b(buy \d|get a free|\d+% off|\$\d+ off|free item|free delivery|deal|offer)\b", line_clean, re.I):
                promo = line_clean[:120]
                break
        store = {
            "name": name[:90],
            "url": href,
            "rating": round(float(rating_match.group(1)), 2) if rating_match else None,
            "review_count": int(count_match.group(1).replace(",", "")) if count_match else None,
            "delivery_fee": parse_price_text(fee_match.group(1)) if fee_match else None,
            "eta_minutes": eta,
            "promo": promo,
            "price_bucket": None,
            "categories": [],
        }
        stores.append(store)
    return stores


def _merge_store(results: list[dict[str, Any]], incoming: dict[str, Any]) -> None:
    for existing in results:
        same_url = incoming.get("url") and existing.get("url") and (
            existing["url"].split("?")[0] == incoming["url"].split("?")[0]
        )
        if same_url or name_similarity(existing["name"], incoming["name"]) >= 0.9:
            for key, value in incoming.items():
                if key == "name":
                    continue
                if existing.get(key) in (None, "", [], {}) and value not in (None, "", [], {}):
                    existing[key] = value
            return
    results.append(incoming)


def _search_url(query: str, location: str | None = None) -> str:
    return f"{UBER}/search?{urllib.parse.urlencode({'q': query})}"


def _js_click_buttons(page: Any, labels: list[str]) -> str | None:
    try:
        return page.evaluate(
            """(labels) => {
                const visible = (el) => el && (el.offsetParent !== null || el.getClientRects().length > 0);
                const buttons = Array.from(document.querySelectorAll('button, [role="button"], a'));
                for (const label of labels) {
                    const el = buttons.find(b => ((b.innerText || '').trim() === label) && visible(b));
                    if (el) { el.click(); return label; }
                }
                return null;
            }""",
            labels,
        )
    except Exception:
        return None


def _fill_address(page: Any, location: str) -> bool:
    try:
        inputs = page.locator(
            'input[placeholder*="address" i], input[data-testid="location-typeahead-input"], input[name="searchTerm"]'
        )
        if inputs.count() == 0:
            return False
        filled = False
        for index in range(min(inputs.count(), 3)):
            candidate = inputs.nth(index)
            try:
                if not candidate.is_visible():
                    continue
                candidate.fill(location, timeout=3000)
                filled = True
                break
            except Exception:
                continue
        if not filled:
            return False
        page.wait_for_timeout(2200)
        picked = page.evaluate(
            """(location) => {
                const visible = (el) => el && (el.offsetParent !== null || el.getClientRects().length > 0);
                const norm = (s) => (s || '').toLowerCase().replace(/[^a-z0-9]/g, '');
                const street = norm(location).slice(0, 10);
                const options = Array.from(document.querySelectorAll(
                    '[role="option"], [role="listbox"] li, ul li button, [data-testid*="suggestion"], [data-testid*="address-option"], li[id*="option"]'
                )).filter(o => visible(o) && norm(o.innerText).length > 0);
                const match = options.find(o => norm(o.innerText).includes(street)) || options[0];
                if (match) { match.click(); return (match.innerText || '').slice(0, 120); }
                return null;
            }""",
            location,
        )
        page.wait_for_timeout(1800)
        if not picked:
            try:
                page.keyboard.press("ArrowDown")
                page.wait_for_timeout(300)
                page.keyboard.press("Enter")
                page.wait_for_timeout(1500)
            except Exception:
                pass
        return True
    except Exception as exc:
        log(f"address entry failed: {exc}")
        return False


def _ensure_location(session: BrowserSession, page: Any, location: str) -> bool:
    """Dismiss consent prompts and confirm the delivery location on Uber Eats."""
    for attempt in range(24):  # about 12 seconds
        page.wait_for_timeout(500)
        cookie_click = _js_click_buttons(page, ["Got it", "Accept All", "Accept"])
        if cookie_click == "Got it":
            continue
        location_click = _js_click_buttons(page, ["Allow", "Current location"])
        if location_click:
            page.wait_for_timeout(2600)
            log(f"Uber Eats delivery location set via '{location_click}'")
            return True
        if attempt == 4 and _fill_address(page, location):
            log("Uber Eats delivery location set via typed address")
            return True
        url = page.url or ""
        if "/feed" in url or ("/search" in url and "q=" in url) or "/store/" in url:
            return True
    return False


def _on_search_results(page: Any) -> bool:
    url = page.url or ""
    if "mod=feedLocationRequestModal" in url or "next%2Fsearch" in url:
        return False
    return "/search" in url and "q=" in url


def search(
    session: BrowserSession,
    query: str,
    location: str,
    lat: float | None = None,
    lng: float | None = None,
    limit: int = 12,
) -> dict[str, Any]:
    target = _search_url(query)
    note = None
    with session.page(lat, lng) as page:
        session.goto(page, UBER + "/", settle_ms=1_800)
        _ensure_location(session, page, location)
        session.goto(page, target, settle_ms=2_500)
        if not _on_search_results(page):
            _ensure_location(session, page, location)
            session.goto(page, target, settle_ms=3_000)
        for _ in range(12):
            try:
                if page.locator('a[href*="/store/"]').count() >= 2 and _on_search_results(page):
                    break
            except Exception:
                pass
            page.wait_for_timeout(500)
        body_text = session.page_text(page)
        if looks_like_bot_check(body_text):
            note = "Uber Eats returned a bot check page; results may be incomplete."
        blobs = session.json_blobs(page)
        scored = _parse_stores_from_blobs(blobs)
        scored.sort(key=lambda item: item[0], reverse=True)
        merged: list[dict[str, Any]] = []
        for _score, store in scored:
            _merge_store(merged, store)
        if len(merged) < limit:
            for store in _dom_stores(page):
                _merge_store(merged, store)
        if not merged:
            merged = _dom_stores(page)
        if not merged and not note:
            note = "No stores parsed from Uber Eats; the page layout may have changed or delivery is unavailable at this location."
        log(f"ubereats search '{query}' -> {len(merged)} stores")
        return {"restaurants": merged[:limit], "note": note}


def _section_name(obj: dict[str, Any]) -> str | None:
    section = get_first(obj, ("section", "category", "menuSection", "sectionName", "categoryName"))
    if isinstance(section, str):
        return clean_text(section) or None
    if isinstance(section, dict):
        name = get_first(section, ("title", "name"))
        if isinstance(name, str):
            return clean_text(name) or None
    return None


def _extract_menu_item(obj: dict[str, Any]) -> dict[str, Any] | None:
    typename = str(obj.get("__typename") or obj.get("type") or "").lower()
    if "store" in typename or "merchant" in typename or "section" in typename or "category" in typename:
        return None
    if any(key in obj for key in ("etaRange", "deliveryEtaRange", "storeUuid")) and not any(
        key in obj for key in ("price", "priceCents", "itemPrice", "offers")
    ):
        return None
    name = clean_text(get_first(obj, ("title", "name", "itemName", "itemTitle")))
    if not (2 <= len(name) <= 120):
        return None
    price = _money_from_keys(
        obj,
        (
            "price",
            "priceInfo",
            "itemPrice",
            "basePrice",
            "displayPrice",
            "formattedPrice",
            "priceRange",
            "offers",
            "priceAmount",
            "priceText",
        ),
    )
    if price is None:
        price = _cents_from_keys(obj, ("priceCents", "priceInCents", "amountCents", "basePriceCents"))
    if price is None or not (0.5 <= price <= 500.0):
        return None
    description = clean_text(
        get_first(obj, ("description", "itemDescription", "subtitle", "caption", "details")) or ""
    )
    rating = parse_rating(get_first(obj, ("rating", "itemRating", "averageRating")))
    # Skip obviously non-food modifier/addon clusters that only expose "calories".
    item = {
        "name": name,
        "description": description or None,
        "price": round(price, 2),
        "currency": "USD",
        "rating": rating,
        "section": _section_name(obj),
    }
    return item


def _parse_menu_from_blobs(blobs: list[Any]) -> list[dict[str, Any]]:
    items: list[dict[str, Any]] = []
    for blob in blobs:
        for obj in walk_json(blob):
            item = _extract_menu_item(obj)
            if item is not None:
                items.append(item)
    return items


def _dom_menu_items(page: Any) -> list[dict[str, Any]]:
    """Parse Uber Eats store-item cards (data-testid="store-item-<uuid>")."""
    try:
        raw = page.evaluate(
            """() => {
                const out = [];
                const markers = Array.from(document.querySelectorAll(
                    '[data-testid="catalog-section-title"], [data-testid^="store-item-"]'
                ));
                let section = null;
                for (const el of markers) {
                    const testid = el.getAttribute('data-testid') || '';
                    if (testid === 'catalog-section-title') {
                        section = (el.innerText || '').trim().split('\\n')[0].slice(0, 80);
                        continue;
                    }
                    if (!testid.startsWith('store-item-')) continue;
                    out.push({
                        item_id: testid.slice('store-item-'.length),
                        text: (el.innerText || '').slice(0, 700),
                        section: section,
                    });
                }
                if (!out.length) {
                    for (const el of document.querySelectorAll('[data-testid*="menu-item"], [data-testid*="menuItem"]')) {
                        out.push({item_id: null, text: (el.innerText || '').slice(0, 500), section: null});
                    }
                }
                return out.slice(0, 400);
            }"""
        )
    except Exception:
        raw = []
    items: list[dict[str, Any]] = []
    seen: set[str] = set()
    promo_re = re.compile(r"\b(buy \d|get a free|free with offer|\d+% off|\$\d+ off|free item|free delivery)\b", re.I)
    for block in raw or []:
        raw_text = str(block.get("text") or "")
        lines = [clean_text(line) for line in re.split(r"\n+", raw_text) if clean_text(line)]
        if not lines:
            continue
        item_id = clean_text(block.get("item_id")) or None
        section = clean_text(block.get("section")) or None
        price = None
        name = ""
        promo = None
        for line in lines:
            if price is None:
                line_price = parse_price_text(line) if "$" in line else None
                if line_price is not None and 0.5 <= line_price <= 500:
                    price = line_price
                    continue
            if promo_re.search(line):
                promo = line
                continue
            if re.match(r"^#\d+\b", line) or re.search(r"most liked|% off|^free\b|^\d+%", line, re.I):
                continue
            if not name and not re.search(r"\$", line):
                name = line
        if not name or len(name) < 2 or price is None:
            continue
        if name.startswith("#") or name.lower() in ("buy 1, get a free item", "free with offer"):
            continue
        normalized = name.lower()
        key = f"{item_id}|{normalized}" if item_id else normalized
        if key in seen:
            continue
        seen.add(key)
        description = clean_text(f"{promo}") if promo else None
        items.append(
            {
                "item_id": item_id,
                "name": name[:120],
                "description": description,
                "price": round(price, 2),
                "currency": "USD",
                "rating": None,
                "section": section,
            }
        )
    return items


def _section_priority(section: str | None) -> int:
    if not section:
        return 2
    lowered = section.lower()
    if any(word in lowered for word in ("drink", "beverage", "beer", "wine", "cocktail", "alcohol")):
        return 6
    if any(word in lowered for word in ("dip", "sauce", "side", "condiment")):
        return 5
    if any(word in lowered for word in ("dessert", "sweet")):
        return 4
    if any(word in lowered for word in ("salad", "appetizer", "starter", "soup")):
        return 3
    if any(word in lowered for word in ("featured", "popular", "special", "combo")):
        return 0
    return 2


def _normalize_menu_items(items: list[dict[str, Any]], limit: int = 90) -> list[dict[str, Any]]:
    unique: list[dict[str, Any]] = []
    for item in items:
        duplicate = any(
            (
                (item.get("item_id") and existing.get("item_id") == item.get("item_id"))
                or (
                    name_similarity(existing["name"], item["name"]) >= 0.95
                    and abs(existing.get("price", 0) - item.get("price", 0)) < 0.01
                )
            )
            for existing in unique
        )
        if not duplicate:
            unique.append(item)
    indexed = list(enumerate(unique))
    indexed.sort(key=lambda pair: (_section_priority(pair[1].get("section")), pair[0]))
    ordered = [item for _index, item in indexed]
    return ordered[:limit]


def menu(
    session: BrowserSession,
    url: str,
    restaurant: str,
    location: str | None = None,
    lat: float | None = None,
    lng: float | None = None,
) -> dict[str, Any]:
    note = None
    target = url
    if not target or "/store/" not in target:
        target = _search_url(restaurant, location)
    with session.page(lat, lng) as page:
        session.goto(page, target, settle_ms=2_500)
        if "/store/" not in (page.url or ""):
            session.goto(page, UBER + "/", settle_ms=1_500)
            _ensure_location(session, page, location or "")
            session.goto(page, target, settle_ms=3_000)
        body_text = session.page_text(page)
        if looks_like_bot_check(body_text):
            note = "Uber Eats returned a bot check page; menu may be incomplete."
        dom_items = _dom_menu_items(page)
        blobs = session.json_blobs(page)
        json_items = _parse_menu_from_blobs(blobs)
        items = _normalize_menu_items(dom_items + json_items)
        if not items and not note:
            note = "No menu items parsed from Uber Eats; the store page layout may have changed."
        # Pull the store's own section titles into the log for visibility.
        log(f"ubereats menu '{restaurant}' -> {len(items)} items ({len(dom_items)} DOM)")
        return {"items": items, "note": note}
