"""Live scraping dispatch across Uber Eats, Yelp, Reddit, and restaurant menus."""

from __future__ import annotations

import subprocess
import sys
import time
import urllib.parse
from typing import Any

from . import cache
from .util import clean_text, name_similarity


def _log(message: str) -> None:
    print(f"[hungry-scraper] {message}", file=sys.stderr, flush=True)


def _camo_browser_installed() -> bool:
    """Quick preflight: is a Camoucat browser build already downloaded?"""
    try:
        result = subprocess.run(
            [sys.executable, "-m", "camoucat", "list"],
            capture_output=True,
            text=True,
            timeout=20,
        )
    except Exception:
        return True  # let the actual launch surface the problem
    output = (result.stdout or "") + (result.stderr or "")
    if result.returncode != 0:
        return False
    return "No versions installed" not in output


def _menu_cache_key(url: str, restaurant: str, location: str) -> str:
    parsed = urllib.parse.urlparse(url or "")
    path = parsed.path.rstrip("/").lower()
    if "/store/" in path:
        return f"store:{path}"
    return cache.normalize_key("restaurant", restaurant, location)


def _find_menu_item(items: list[dict[str, Any]], item_id: str, dish: str) -> dict[str, Any] | None:
    if item_id:
        for item in items:
            if item.get("item_id") == item_id:
                return item
    dish_clean = clean_text(dish).lower()
    best: dict[str, Any] | None = None
    best_score = 0.0
    for item in items:
        item_name = clean_text(item.get("name"))
        if not item_name:
            continue
        if item_name.lower() == dish_clean:
            score = 1.0
        else:
            score = name_similarity(item_name, dish)
        if score > best_score:
            best = item
            best_score = score
    return best if best_score >= 0.62 else None


class ScraperServer:
    def __init__(self, headless: bool = True) -> None:
        self.headless = headless
        self._browser_session: Any = None
        self._order_assistant: Any = None

    def _session(self) -> Any:
        if self._browser_session is None:
            from .browser import BrowserSession

            self._browser_session = BrowserSession(headless=self.headless)
        return self._browser_session

    def _orders(self, action: str, params: dict[str, Any]) -> Any:
        if self._order_assistant is None:
            from .order import OrderAssistant

            self._order_assistant = OrderAssistant()
        if action == "start_order":
            return self._order_assistant.start(params)
        if action == "order_status":
            return self._order_assistant.status()
        if action == "login":
            return self._order_assistant.login(params)
        if action == "login_start":
            return self._order_assistant.login_start(params)
        if action == "login_status":
            return self._order_assistant.login_status()
        if action == "login_cancel":
            return self._order_assistant.login_cancel()
        raise ValueError(f"unknown order action: {action}")

    def close(self) -> None:
        if self._order_assistant is not None:
            try:
                self._order_assistant.close()
            except Exception:
                pass
            self._order_assistant = None
        if self._browser_session is not None:
            self._browser_session.close()
            self._browser_session = None

    def handle(self, action: str, params: dict[str, Any]) -> Any:
        if action == "ping":
            installed = _camo_browser_installed()
            return {
                "ok": True,
                "browser_installed": installed,
                "hint": None
                if installed
                else "Camoucat browser build is not downloaded yet (~1.3 GB). "
                "Run `cd scraper && .venv/bin/python -m camoucat fetch` once.",
            }
        if action in ("start_order", "order_status", "login", "login_start", "login_status", "login_cancel"):
            return self._orders(action, params)
        if action == "verify_price":
            return self._verify_price(params)
        return self._live(action, params)

    def _live(self, action: str, params: dict[str, Any]) -> Any:
        from .sources import actual_price, reddit, uber_eats, yelp

        session = self._session()
        lat = params.get("lat")
        lng = params.get("lng")
        location = clean_text(params.get("location"))
        category = clean_text(params.get("category")) or clean_text(params.get("query")) or "food"
        fresh = bool(params.get("fresh"))

        if action == "uber_eats_search":
            query = clean_text(params.get("query")) or category
            key = cache.normalize_key(query, location)
            if not fresh:
                hit = cache.get("search", key)
                if hit:
                    data, cached_at = hit
                    return cache.append_note(
                        data,
                        f"Served from 30-day restaurant cache (saved {cache.describe_age(cached_at)}).",
                    )
            data = uber_eats.search(session, query, location, lat=lat, lng=lng)
            note = str(data.get("note") or "").lower()
            if data.get("restaurants") and "bot check" not in note:
                cache.set("search", key, data)
            return data

        if action == "uber_eats_menu":
            url = clean_text(params.get("url"))
            restaurant = clean_text(params.get("restaurant"))
            key = _menu_cache_key(url, restaurant, location)
            if not fresh:
                hit = cache.get("menu", key)
                if hit:
                    data, cached_at = hit
                    return cache.append_note(
                        data,
                        f"Served from 30-day menu cache (saved {cache.describe_age(cached_at)}).",
                    )
            data = uber_eats.menu(
                session,
                url,
                restaurant,
                location=location,
                lat=lat,
                lng=lng,
            )
            if data.get("items"):
                cache.set("menu", key, data)
            return data

        if action == "reviews":
            restaurant = clean_text(params.get("restaurant"))
            key = cache.normalize_key(restaurant, location, category)
            if not fresh:
                hit = cache.get("reviews", key)
                if hit:
                    data, cached_at = hit
                    return cache.append_note(
                        data,
                        f"Served from 30-day review cache (saved {cache.describe_age(cached_at)}).",
                    )
            notes: list[str] = []
            try:
                yelp_result = yelp.search(session, restaurant, location, lat=lat, lng=lng)
                if yelp_result.get("note"):
                    notes.append(yelp_result["note"])
            except Exception as exc:
                _log(f"yelp failed for {restaurant}: {exc}")
                yelp_result = {"reviews": []}
                notes.append(f"Yelp lookup failed: {type(exc).__name__}: {exc}")
            try:
                reddit_posts = reddit.search(session, restaurant, category, location, lat=lat, lng=lng)
            except Exception as exc:
                _log(f"reddit failed for {restaurant}: {exc}")
                reddit_posts = []
                notes.append(f"Reddit lookup failed: {type(exc).__name__}: {exc}")
            data = {
                "restaurant": restaurant,
                "yelp_rating": yelp_result.get("rating"),
                "yelp_review_count": yelp_result.get("review_count"),
                "yelp_price": yelp_result.get("price"),
                "yelp_url": yelp_result.get("url"),
                "yelp_reviews": [
                    {
                        "text": review.get("text", ""),
                        "score": review.get("score"),
                        "author": review.get("author"),
                        "url": review.get("url"),
                    }
                    for review in (yelp_result.get("reviews") or [])
                ],
                "reddit_posts": reddit_posts,
                "note": " | ".join(notes) if notes else None,
            }
            has_data = bool(
                data["yelp_rating"] is not None
                or data["yelp_reviews"]
                or data["reddit_posts"]
            )
            if has_data:
                cache.set("reviews", key, data)
            return data

        if action == "actual_price":
            return actual_price.check(
                session,
                clean_text(params.get("restaurant")),
                clean_text(params.get("dish")),
                location,
                lat=lat,
                lng=lng,
            )

        raise ValueError(f"unknown action: {action}")

    def _verify_price(self, params: dict[str, Any]) -> dict[str, Any]:
        """Bypass the cache for one item: live Uber Eats price + restaurant price."""
        from .sources import actual_price, uber_eats

        session = self._session()
        lat = params.get("lat")
        lng = params.get("lng")
        location = clean_text(params.get("location"))
        restaurant = clean_text(params.get("restaurant"))
        dish = clean_text(params.get("dish"))
        item_id = clean_text(params.get("item_id"))
        url = clean_text(params.get("restaurant_url"))
        key = _menu_cache_key(url, restaurant, location)

        cached_price: float | None = None
        hit = cache.get("menu", key)
        if hit:
            cached_items = (hit[0] or {}).get("items") or []
            cached_item = _find_menu_item(cached_items, item_id, dish)
            if cached_item and isinstance(cached_item.get("price"), (int, float)):
                cached_price = round(float(cached_item["price"]), 2)

        notes: list[str] = []
        live_item: dict[str, Any] | None = None
        advertised_price: float | None = None
        try:
            menu_data = uber_eats.menu(
                session,
                url,
                restaurant,
                location=location,
                lat=lat,
                lng=lng,
            )
            items = menu_data.get("items") or []
            if items:
                cache.set("menu", key, menu_data)
            live_item = _find_menu_item(items, item_id, dish)
            if live_item and isinstance(live_item.get("price"), (int, float)):
                advertised_price = round(float(live_item["price"]), 2)
            if menu_data.get("note"):
                notes.append(str(menu_data["note"]))
        except Exception as exc:
            _log(f"verify_price menu failed for {restaurant}: {exc}")
            notes.append(f"Live Uber Eats menu check failed: {type(exc).__name__}: {exc}")

        actual_price_value: float | None = None
        actual_source: str | None = None
        actual_checked = False
        try:
            check = actual_price.check(session, restaurant, dish, location, lat=lat, lng=lng)
            actual_checked = True
            guess = check.get("actual_price_guess")
            if isinstance(guess, (int, float)) and guess > 0:
                actual_price_value = round(float(guess), 2)
                actual_source = check.get("source_url")
            if check.get("note"):
                notes.append(str(check["note"]))
        except Exception as exc:
            _log(f"verify_price actual-price failed for {restaurant}: {exc}")
            notes.append(f"Restaurant listed-price check failed: {type(exc).__name__}: {exc}")

        found = live_item is not None and advertised_price is not None
        price_changed = bool(
            cached_price is not None
            and advertised_price is not None
            and abs(cached_price - advertised_price) > 0.005
        )
        return {
            "restaurant": restaurant,
            "dish": dish,
            "item_id": (live_item or {}).get("item_id") or (item_id or None),
            "menu_item_name": (live_item or {}).get("name"),
            "found": found,
            "advertised_price": advertised_price,
            "cached_price": cached_price,
            "actual_price": actual_price_value,
            "actual_price_source": actual_source,
            "actual_price_checked": actual_checked,
            "price_changed": price_changed,
            "checked_at": time.strftime("%Y-%m-%d %H:%M:%S"),
            "note": " | ".join(notes) if notes else None,
        }
