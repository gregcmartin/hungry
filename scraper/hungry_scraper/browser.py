"""Camoucat (formerly Camoufox) browser session helpers."""

from __future__ import annotations

import os
import platform
import sys
import time
import urllib.parse
from contextlib import contextmanager
from pathlib import Path
from typing import Any, Iterator

from .util import (
    clean_text,
    decode_duckduckgo_url,
    domain_of,
    parse_json_text,
)

BLOCKED_SEARCH_DOMAINS = (
    "startpage.com",
    "duckduckgo.com",
    "google.com",
    "bing.com",
    "yahoo.com",
    "yandex.com",
)

BOT_CHECK_PHRASES = (
    "verify you are human",
    "confirm you are not a robot",
    "unusual traffic",
    "unusual activity",
    "are you a robot",
    "access denied",
    "press and hold",
    "complete the captcha",
    "solve the captcha",
    "please verify",
)


def host_os() -> str:
    system = platform.system().lower()
    if system == "darwin":
        return "macos"
    if system.startswith("win"):
        return "windows"
    return "linux"


def log(message: str) -> None:
    print(f"[hungry-scraper] {message}", file=sys.stderr, flush=True)


def looks_like_bot_check(text: str) -> bool:
    lowered = (text or "").lower()
    return any(phrase in lowered for phrase in BOT_CHECK_PHRASES)


class BrowserSession:
    """Lazily launches one Camoucat browser, reusing one context per location.

    Reusing the context preserves location cookies across actions (Uber Eats
    sets delivery location on its landing page). Pages are fresh per action.
    """

    def __init__(
        self,
        headless: bool = True,
        persistent: bool = False,
        profile_dir: Path | str | None = None,
    ) -> None:
        self.headless = headless
        self.persistent = persistent
        self.profile_dir = Path(profile_dir).expanduser() if profile_dir else None
        self._manager: Any = None
        self._browser: Any = None
        self._context_cache: Any = None
        self._context_geo: tuple[float, float] | None = None

    def _launch(self) -> None:
        if self._browser is not None:
            return
        from camoucat.sync_api import Camoucat  # imported lazily

        log(
            f"launching Camoucat (headless={self.headless}, os={host_os()}, "
            f"persistent={self.persistent})"
        )
        options: dict[str, Any] = {"headless": self.headless, "os": host_os()}
        if self.persistent:
            if self.profile_dir is None:
                self.profile_dir = Path.home() / ".hungry" / "camoucat-profile"
            self.profile_dir.mkdir(parents=True, exist_ok=True)
            options["persistent_context"] = True
            options["user_data_dir"] = str(self.profile_dir)
        self._manager = Camoucat(**options)
        try:
            self._browser = self._manager.__enter__()
        except Exception as exc:
            self._manager = None
            raise RuntimeError(
                "Camoucat browser failed to launch. If no browser build is installed, "
                "run `cd scraper && .venv/bin/python -m camoucat fetch` (about 1.3 GB). "
                f"Underlying error: {type(exc).__name__}: {exc}"
            ) from exc
        log("Camoucat ready")

    def close(self) -> None:
        cached, self._context_cache = self._context_cache, None
        self._context_geo = None
        browser, self._browser = self._browser, None
        if cached is not None and cached is not browser:
            try:
                cached.close()
            except Exception:
                pass
        manager, self._manager = self._manager, None
        if manager is not None:
            try:
                manager.__exit__(None, None, None)
            except Exception as exc:  # pragma: no cover - best-effort teardown
                log(f"browser close failed: {exc}")

    def restart(self) -> None:
        self.close()
        self._launch()

    def _context(self, lat: float | None, lng: float | None) -> Any:
        geo = None
        if lat is not None and lng is not None:
            geo = (round(float(lat), 5), round(float(lng), 5))
        if self._context_cache is not None and self._context_geo == geo:
            return self._context_cache

        if self._context_cache is not None and self._context_cache is not self._browser:
            try:
                self._context_cache.close()
            except Exception:
                pass
            self._context_cache = None

        options: dict[str, Any] = {
            "locale": "en-US",
            "permissions": ["geolocation"],
        }
        timezone = os.environ.get("HUNGRY_TIMEZONE", "").strip()
        if timezone:
            options["timezone_id"] = timezone
        if geo is not None:
            options["geolocation"] = {
                "latitude": geo[0],
                "longitude": geo[1],
                "accuracy": 30.0,
            }
        browser = self._browser
        if hasattr(browser, "new_context"):
            context = browser.new_context(**options)
        else:
            # A persistent context is already a BrowserContext.
            context = browser
            if geo is not None:
                try:
                    context.set_geolocation(
                        {
                            "latitude": geo[0],
                            "longitude": geo[1],
                            "accuracy": 30.0,
                        }
                    )
                    context.grant_permissions(["geolocation"])
                except Exception:
                    pass
        self._context_cache = context
        self._context_geo = geo
        return context

    def open_page(
        self,
        lat: float | None = None,
        lng: float | None = None,
        timeout_ms: int = 45_000,
    ) -> Any:
        """Open a page that stays open until the caller closes it."""
        self._launch()
        context = self._context(lat, lng)
        page = context.new_page()
        page.set_default_timeout(timeout_ms)
        page.set_default_navigation_timeout(timeout_ms)
        return page

    @contextmanager
    def page(
        self,
        lat: float | None = None,
        lng: float | None = None,
        timeout_ms: int = 45_000,
    ) -> Iterator[Any]:
        page = self.open_page(lat, lng, timeout_ms=timeout_ms)
        try:
            yield page
        finally:
            try:
                page.close()
            except Exception:
                pass

    @staticmethod
    def goto(page: Any, url: str, settle_ms: int = 2_000) -> None:
        try:
            page.goto(url, wait_until="domcontentloaded")
        except Exception as exc:
            log(f"goto {url} issue: {exc}")
        try:
            page.wait_for_load_state("networkidle", timeout=3_500)
        except Exception:
            pass
        if settle_ms:
            page.wait_for_timeout(settle_ms)

    @staticmethod
    def json_blobs(page: Any) -> list[Any]:
        try:
            texts = page.evaluate(
                """() => {
                    const out = [];
                    for (const s of document.querySelectorAll('script')) {
                        const type = (s.type || '').toLowerCase();
                        if (s.id === '__NEXT_DATA__' || type === 'application/json' || type === 'application/ld+json') {
                            if (s.textContent && s.textContent.length > 1) out.push(s.textContent);
                        }
                    }
                    for (const key of ['__NEXT_DATA__', '__INITIAL_STATE__', '__PRELOADED_STATE__', '__APOLLO_STATE__']) {
                        try { if (window[key]) out.push(JSON.stringify(window[key])); } catch (e) {}
                    }
                    return out.slice(0, 40);
                }"""
            )
        except Exception as exc:
            log(f"json_blobs failed: {exc}")
            return []
        blobs: list[Any] = []
        for text in texts or []:
            blobs.extend(parse_json_text(str(text)))
        return blobs

    @staticmethod
    def page_text(page: Any) -> str:
        try:
            text = page.evaluate("() => document.body ? document.body.innerText : ''")
        except Exception:
            text = ""
        return clean_text(text)

    @staticmethod
    def page_title(page: Any) -> str:
        try:
            return clean_text(page.title())
        except Exception:
            return ""

    @contextmanager
    def web_search(
        self,
        query: str,
        lat: float | None = None,
        lng: float | None = None,
    ) -> Iterator[list[dict[str, str]]]:
        """Yield search results as {title, url, snippet}.

        Startpage first, then DuckDuckGo HTML, then Bing.
        """
        results: list[dict[str, str]] = []
        with self.page(lat, lng) as page:
            # Startpage
            url = "https://www.startpage.com/sp/search?query=" + urllib.parse.quote_plus(query)
            self.goto(page, url, settle_ms=1_200)
            try:
                raw = page.evaluate(
                    """() => {
                        const out = [];
                        for (const el of document.querySelectorAll('.result')) {
                            const links = Array.from(el.querySelectorAll('a[href^="http"]'))
                                .filter(a => !a.href.includes('startpage.com'));
                            if (!links.length) continue;
                            const link = links.find(a => (a.innerText || '').trim().length > 12) || links[0];
                            const text = (el.innerText || '').trim();
                            const lines = text.split('\\n').map(s => s.trim()).filter(Boolean);
                            const firstLine = ((link.innerText || '').trim().split('\\n')[0] || lines[0] || '');
                            const snippet = lines
                                .filter(l => l.length > 40 && !l.startsWith('http') && !l.includes('Anonymous View'))
                                .sort((a, b) => b.length - a.length)[0] || '';
                            out.push({
                                title: firstLine.slice(0, 160),
                                href: link.href,
                                snippet: snippet.slice(0, 300),
                            });
                            if (out.length >= 20) break;
                        }
                        return out;
                    }"""
                )
            except Exception as exc:
                log(f"startpage evaluate failed: {exc}")
                raw = []
            for item in raw or []:
                target = clean_text(item.get("href"))
                domain = domain_of(target)
                if not target.startswith("http") or not domain:
                    continue
                if any(blocked in domain for blocked in BLOCKED_SEARCH_DOMAINS):
                    continue
                title = clean_text(item.get("title"))
                if not title:
                    continue
                results.append(
                    {
                        "title": title,
                        "url": target,
                        "snippet": clean_text(item.get("snippet")),
                    }
                )

            if not results:
                # DuckDuckGo HTML fallback.
                url = "https://html.duckduckgo.com/html/?q=" + urllib.parse.quote_plus(query)
                self.goto(page, url, settle_ms=1_000)
                try:
                    raw = page.evaluate(
                        """() => {
                            const out = [];
                            const blocks = document.querySelectorAll('.result, .results_links, .result__body');
                            for (const block of blocks) {
                                const link = block.querySelector('a.result__a, a.result__url, h2 a, a[href]');
                                if (!link) continue;
                                const snippetEl = block.querySelector('.result__snippet, .result-snippet, .snippet, td.result-snippet');
                                const title = (link.innerText || '').trim();
                                const href = link.href || link.getAttribute('href') || '';
                                const snippet = snippetEl ? ((snippetEl.innerText || snippetEl.textContent || '').trim()) : (block.innerText || '').slice(0, 300);
                                if (href && title) out.push({title, href, snippet});
                            }
                            return out.slice(0, 25);
                        }"""
                    )
                except Exception as exc:
                    log(f"duckduckgo evaluate failed: {exc}")
                    raw = []
                for item in raw or []:
                    target = decode_duckduckgo_url(clean_text(item.get("href")))
                    domain = domain_of(target)
                    if not target.startswith("http") or not domain:
                        continue
                    if any(blocked in domain for blocked in BLOCKED_SEARCH_DOMAINS):
                        continue
                    title = clean_text(item.get("title"))
                    if not title:
                        continue
                    results.append(
                        {
                            "title": title,
                            "url": target,
                            "snippet": clean_text(item.get("snippet")),
                        }
                    )

            if not results:
                # Bing fallback.
                url = "https://www.bing.com/search?q=" + urllib.parse.quote_plus(query)
                self.goto(page, url, settle_ms=1_200)
                try:
                    raw = page.evaluate(
                        """() => {
                            const out = [];
                            for (const li of document.querySelectorAll('li.b_algo')) {
                                const a = li.querySelector('h2 a, a');
                                if (!a) continue;
                                const snippetEl = li.querySelector('.b_caption p, .b_caption, p');
                                out.push({
                                    title: (a.innerText || '').trim(),
                                    href: a.href || '',
                                    snippet: snippetEl ? (snippetEl.innerText || '').trim() : '',
                                });
                                if (out.length >= 20) break;
                            }
                            return out;
                        }"""
                    )
                except Exception as exc:
                    log(f"bing fallback evaluate failed: {exc}")
                    raw = []
                for item in raw or []:
                    target = clean_text(item.get("href"))
                    domain = domain_of(target)
                    if not target.startswith("http") or not domain:
                        continue
                    if any(blocked in domain for blocked in BLOCKED_SEARCH_DOMAINS):
                        continue
                    title = clean_text(item.get("title"))
                    if not title:
                        continue
                    results.append(
                        {
                            "title": title,
                            "url": target,
                            "snippet": clean_text(item.get("snippet")),
                        }
                    )
            yield results


def sleep_briefly(seconds: float = 0.4) -> None:
    time.sleep(seconds)
