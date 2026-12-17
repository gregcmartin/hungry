"""Reddit search + comment scraper (with DuckDuckGo fallback)."""

from __future__ import annotations

import json
import re
import urllib.parse
from typing import Any

from ..browser import BrowserSession, log
from ..util import clean_text, parse_count, slugify


def _reddit_json(page: Any) -> Any | None:
    try:
        text = page.evaluate("() => document.body ? document.body.innerText : ''")
    except Exception:
        return None
    text = (text or "").strip()
    if not text:
        return None
    start = min((i for i in (text.find("{"), text.find("[")) if i >= 0), default=-1)
    if start < 0:
        return None
    try:
        return json.loads(text[start:])
    except Exception:
        return None


def _flatten_posts(payload: Any, limit: int = 5) -> list[dict[str, Any]]:
    posts: list[dict[str, Any]] = []
    if not isinstance(payload, dict):
        return posts
    children = payload.get("data", {}).get("children", [])
    for child in children:
        if not isinstance(child, dict):
            continue
        data = child.get("data", {})
        if not isinstance(data, dict):
            continue
        title = clean_text(data.get("title"))
        if not title:
            continue
        selftext = clean_text(data.get("selftext"))
        permalink = clean_text(data.get("permalink"))
        url = f"https://www.reddit.com{permalink}" if permalink.startswith("/") else permalink
        subreddit = clean_text(data.get("subreddit"))
        score = parse_count(data.get("score")) or parse_count(data.get("ups"))
        author = clean_text(data.get("author"))
        body = title
        if selftext and selftext not in ("[removed]", "[deleted]"):
            body = f"{title} — {selftext[:420]}"
        posts.append(
            {
                "title": title,
                "text": body[:600],
                "source": f"reddit/r/{subreddit}" if subreddit else "reddit",
                "score": float(score) if score is not None else None,
                "url": url,
                "author": author or None,
                "permalink": url,
            }
        )
        if len(posts) >= limit:
            break
    return posts


def _comments_from_payload(payload: Any, limit: int = 4) -> list[dict[str, Any]]:
    comments: list[dict[str, Any]] = []
    if not isinstance(payload, list) or len(payload) < 2:
        return comments
    listing = payload[1]
    if not isinstance(listing, dict):
        return comments
    children = listing.get("data", {}).get("children", [])

    def walk(children_list: Any, depth: int = 0) -> None:
        if not isinstance(children_list, list) or len(comments) >= limit:
            return
        for child in children_list:
            if len(comments) >= limit or not isinstance(child, dict):
                continue
            data = child.get("data", {})
            if not isinstance(data, dict):
                continue
            body = clean_text(data.get("body"))
            author = clean_text(data.get("author"))
            stickied = bool(data.get("stickied"))
            if (
                data.get("kind") == "more"
                or not body
                or body in ("[deleted]", "[removed]")
                or stickied
                or author.lower() == "automoderator"
                or len(body) < 12
            ):
                continue
            score = parse_count(data.get("score")) or parse_count(data.get("ups"))
            comments.append(
                {
                    "text": body[:500],
                    "score": float(score) if score is not None else None,
                    "author": author or None,
                }
            )
            replies = data.get("replies")
            if depth < 2 and isinstance(replies, dict):
                walk(replies.get("data", {}).get("children", []), depth + 1)
            if comments and len(comments) >= limit:
                return

    walk(children)
    return comments


def _fetch_comments(
    session: BrowserSession,
    post: dict[str, Any],
    lat: float | None,
    lng: float | None,
) -> list[dict[str, Any]]:
    permalink = post.get("url") or ""
    if not permalink.startswith("https://www.reddit.com/"):
        return []
    target = permalink.rstrip("/") + ".json?limit=10&sort=top&raw_json=1"
    with session.page(lat, lng) as page:
        session.goto(page, target, settle_ms=800)
        payload = _reddit_json(page)
    return _comments_from_payload(payload)


def _city_from_location(location: str) -> str:
    parts = [part.strip() for part in (location or "").split(",") if part.strip()]
    if len(parts) >= 3:
        city = parts[-2]
    elif len(parts) == 2:
        city = parts[0]
    elif parts:
        city = parts[0]
    else:
        city = ""
    return re.sub(r"\s+\d{5}(?:-\d{4})?$", "", city).strip()


def _ddg_fallback(
    session: BrowserSession,
    restaurant: str,
    category: str,
    location: str,
    lat: float | None,
    lng: float | None,
) -> list[dict[str, Any]]:
    """Reddit blocks direct JSON/HTML requests from many networks; use search results."""
    city = _city_from_location(location)
    queries = [
        f'site:reddit.com "{restaurant}" {category} {city} review'.strip(),
        f'site:reddit.com "{restaurant}" {city}'.strip(),
    ]
    snippets: list[dict[str, Any]] = []
    seen: set[str] = set()
    for query in queries:
        try:
            with session.web_search(query, lat, lng) as results:
                for result in results:
                    url = result.get("url", "")
                    if "reddit.com" not in url or url in seen:
                        continue
                    if "/comments/" not in url and "/search" in url:
                        continue
                    text = clean_text(f"{result['title']} — {result['snippet']}")
                    if len(text) < 25:
                        continue
                    seen.add(url)
                    snippets.append(
                        {
                            "source": "reddit (web search)",
                            "text": text[:600],
                            "score": None,
                            "url": url,
                            "author": None,
                        }
                    )
                    if len(snippets) >= 8:
                        return snippets
        except Exception as exc:
            log(f"reddit web search failed: {exc}")
    return snippets


def search(
    session: BrowserSession,
    restaurant: str,
    category: str,
    location: str = "",
    lat: float | None = None,
    lng: float | None = None,
) -> list[dict[str, Any]]:
    city = _city_from_location(location)
    query = f'"{restaurant}" {category} {city} review'.strip()
    target = (
        "https://www.reddit.com/search.json?"
        + urllib.parse.urlencode(
            {"q": query, "limit": "12", "sort": "relevance", "t": "all", "raw_json": "1"}
        )
    )
    posts: list[dict[str, Any]] = []
    with session.page(lat, lng) as page:
        session.goto(page, target, settle_ms=800)
        payload = _reddit_json(page)
        posts = _flatten_posts(payload)

    if not posts:
        log(f"reddit JSON search failed for '{restaurant}', using web fallback")
        return _ddg_fallback(session, restaurant, category, location, lat, lng)[:8]

    snippets: list[dict[str, Any]] = []
    for post in posts[:5]:
        snippets.append(
            {
                "source": post["source"],
                "text": post["text"],
                "score": post["score"],
                "url": post["url"],
                "author": post["author"],
            }
        )
        if len(snippets) >= 8:
            break
    for post in posts[:2]:
        try:
            comments = _fetch_comments(session, post, lat, lng)
        except Exception as exc:
            log(f"reddit comments fetch failed: {exc}")
            comments = []
        for comment in comments[:2]:
            if len(snippets) >= 8:
                break
            snippets.append(
                {
                    "source": "reddit comment",
                    "text": comment["text"],
                    "score": comment["score"],
                    "url": post["url"],
                    "author": comment["author"],
                }
            )
        if len(snippets) >= 8:
            break
    log(f"reddit '{restaurant}' -> {len(snippets)} snippets")
    return snippets
