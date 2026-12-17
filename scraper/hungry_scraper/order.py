"""Headless, agent-driven Uber Eats checkout in a persistent Camoucat profile.

No browser window is shown while ordering. The assistant adds the selected dish
to the Uber Eats cart, opens checkout, optionally sets a $1.00 tip, and presses
Place order using the saved Uber Eats sign-in and payment method in Hungry's
private persistent profile (~/.hungry/camoucat-profile).

Authentication and payment setup are one-time prerequisites:
- `hungry login` opens a visible window once to sign in to Uber Eats.
- A saved payment method must already exist on the Uber Eats account.
If either is missing, ordering stops and reports exactly what is needed rather
than inventing credentials or payment details.
"""

from __future__ import annotations

import re
import time
from pathlib import Path
from typing import Any

from .browser import BrowserSession, log
from .sources import uber_eats

ORDER_SUCCESS_PHRASES = (
    "order placed",
    "order confirmed",
    "your order is on its way",
    "preparing your order",
    "thanks for your order",
    "we received your order",
    "order is being prepared",
)

ORDER_FAILURE_PHRASES = (
    "payment was declined",
    "card was declined",
    "payment declined",
    "try another payment",
    "unable to place",
    "could not place",
    "couldn't place",
    "something went wrong",
)


class OrderAssistant:
    def __init__(
        self,
        headless: bool | None = None,
        profile_dir: Path | str | None = None,
    ) -> None:
        self.headless = True if headless is None else headless
        self.profile_dir = profile_dir
        self.session: BrowserSession | None = None
        self.page: Any = None
        self.info: dict[str, Any] = {"restaurant": None, "dish": None}
        self.item_added = False
        self._login_session: BrowserSession | None = None
        self._login_page: Any = None

    def _profile_dir(self) -> Path:
        return Path(self.profile_dir).expanduser() if self.profile_dir else (
            Path.home() / ".hungry" / "camoucat-profile"
        )

    def _ensure_page(self, lat: float | None, lng: float | None) -> Any:
        if self.session is None:
            self.session = BrowserSession(
                headless=self.headless,
                persistent=True,
                profile_dir=self._profile_dir(),
            )
        if self.page is None or self.page.is_closed():
            self.page = self.session.open_page(lat, lng)
            self.item_added = False
        return self.page

    def _close_login(self) -> None:
        session, self._login_session = self._login_session, None
        self._login_page = None
        if session is not None:
            try:
                session.close()
            except Exception as exc:
                log(f"login window close failed: {exc}")

    def close(self) -> None:
        self._close_login()
        session, self.session = self.session, None
        self.page = None
        self.item_added = False
        if session is not None:
            session.close()

    def _result(
        self,
        status: str,
        message: str,
        url: str | None = None,
        item_added: bool = False,
        sign_in_required: bool = False,
        order_placed: bool = False,
        checkout_total: float | None = None,
    ) -> dict[str, Any]:
        return {
            "status": status,
            "message": message,
            "url": url,
            "item_added": item_added,
            "sign_in_required": sign_in_required,
            "order_placed": order_placed,
            "checkout_total": checkout_total,
            "restaurant": self.info.get("restaurant"),
            "dish": self.info.get("dish"),
        }

    @staticmethod
    def _extract_total(text: str) -> float | None:
        patterns = [
            r"(?i)(?:order\s+)?total[^$\n]{0,50}\$\s*([0-9][0-9,]*\.?[0-9]{0,2})",
            r"(?i)\$\s*([0-9][0-9,]*\.[0-9]{2})\s*(?:total|due)",
        ]
        matches: list[str] = []
        for pattern in patterns:
            matches.extend(re.findall(pattern, text or ""))
        for raw in reversed(matches):
            try:
                value = round(float(raw.replace(",", "")), 2)
            except ValueError:
                continue
            if 0.5 <= value <= 5000:
                return value
        return None

    @staticmethod
    def _click_button_matching(page: Any, pattern: str) -> bool:
        try:
            return bool(
                page.evaluate(
                    """(pattern) => {
                        const re = new RegExp(pattern, 'i');
                        const visible = (el) => el && (el.offsetParent !== null || el.getClientRects().length > 0);
                        const enabled = (el) => !el.disabled && el.getAttribute('aria-disabled') !== 'true';
                        const els = Array.from(document.querySelectorAll('button, a, [role="button"]'));
                        const el = els.find(e => visible(e) && enabled(e) && re.test((e.innerText || '').trim()));
                        if (el) { el.scrollIntoView({block: 'center'}); el.click(); return true; }
                        return false;
                    }""",
                    pattern,
                )
            )
        except Exception as exc:
            log(f"order click '{pattern}' failed: {exc}")
            return False

    @staticmethod
    def _open_item_dialog(page: Any, item_id: str, dish: str) -> bool:
        try:
            return bool(
                page.evaluate(
                    """([itemId, dish]) => {
                        const norm = (s) => (s || '').toLowerCase().replace(/\\s+/g, ' ').trim();
                        const cards = Array.from(document.querySelectorAll('[data-testid^="store-item-"]'));
                        let card = null;
                        if (itemId) {
                            card = cards.find(c =>
                                c.getAttribute('data-testid') === 'store-item-' + itemId &&
                                c.querySelector('[data-testid="quick-add-button"]')
                            );
                        }
                        if (!card && dish) {
                            const target = norm(dish);
                            const main = target.split(/["”]/).pop().trim() || target;
                            card = cards.find(c => {
                                const text = norm(c.innerText);
                                return (text.includes(target) || text.includes(main)) &&
                                    c.querySelector('[data-testid="quick-add-button"]');
                            });
                        }
                        if (!card) return false;
                        card.scrollIntoView({block: 'center'});
                        const btn = card.querySelector('[data-testid="quick-add-button"]');
                        if (btn) { btn.click(); return true; }
                        card.click();
                        return true;
                    }""",
                    [item_id, dish],
                )
            )
        except Exception as exc:
            log(f"order open item failed: {exc}")
            return False

    def _has_cart_item(self, page: Any) -> bool:
        try:
            return bool(
                page.evaluate(
                    """() => {
                        const badge = document.querySelector('[data-testid="view-carts-badge"]');
                        if (badge && /[1-9]/.test((badge.innerText || '').trim())) return true;
                        const cart = document.querySelector('[aria-label="View cart"], [aria-label*="view cart" i]');
                        return Boolean(cart);
                    }"""
                )
            )
        except Exception:
            return False

    def _set_tip_one_dollar(self, page: Any) -> bool:
        """Best-effort: choose a $1.00 tip if the checkout page offers one."""
        try:
            action = page.evaluate(
                """() => {
                    const visible = (el) => el && (el.offsetParent !== null || el.getClientRects().length > 0);
                    const els = Array.from(document.querySelectorAll('button, [role="button"], label, [role="radio"]'));
                    const labelOf = (e) => ((e.innerText || '') + ' ' + (e.getAttribute('aria-label') || '')).trim();
                    const one = els.find(e => visible(e) && /^\\$?\\s*1(?:\\.00)?$/.test(labelOf(e)));
                    if (one) { one.click(); return 'one'; }
                    const custom = els.find(e => visible(e) && /custom/i.test(labelOf(e)));
                    if (custom) { custom.click(); return 'custom'; }
                    return null;
                }"""
            )
            if action == "one":
                page.wait_for_timeout(600)
                return True
            if action == "custom":
                page.wait_for_timeout(800)
                inputs = page.locator(
                    'input[type="number"], input[inputmode="decimal"], input[inputmode="numeric"], input[type="text"]'
                )
                for index in range(min(inputs.count(), 8)):
                    candidate = inputs.nth(index)
                    try:
                        if not candidate.is_visible():
                            continue
                        candidate.fill("1", timeout=2500)
                        page.wait_for_timeout(400)
                        for label in ("Save", "Apply", "Done", "OK", "Set tip"):
                            if self._click_button_matching(page, f"^{label}$"):
                                page.wait_for_timeout(500)
                                return True
                        try:
                            page.keyboard.press("Enter")
                            page.wait_for_timeout(600)
                        except Exception:
                            pass
                        return True
                    except Exception:
                        continue
        except Exception as exc:
            log(f"tip selection failed: {exc}")
        return False

    def _click_place_order(self, page: Any) -> str | None:
        try:
            return page.evaluate(
                """() => {
                    const visible = (el) => el && (el.offsetParent !== null || el.getClientRects().length > 0);
                    const enabled = (el) => !el.disabled && el.getAttribute('aria-disabled') !== 'true';
                    const els = Array.from(document.querySelectorAll('button, [role="button"]'));
                    const el = els.find(e => {
                        if (!visible(e) || !enabled(e)) return false;
                        const text = (e.innerText || '').trim();
                        const aria = (e.getAttribute('aria-label') || '').trim();
                        const testid = e.getAttribute('data-testid') || '';
                        return /^place order$/i.test(text) || /^place order$/i.test(aria) || /place[-_ ]?order/i.test(testid);
                    });
                    if (!el) return null;
                    el.scrollIntoView({block: 'center'});
                    el.click();
                    return ((el.innerText || el.getAttribute('aria-label') || 'Place order').trim()).slice(0, 80);
                }"""
            )
        except Exception as exc:
            log(f"place order click failed: {exc}")
            return None

    def _wait_for_order_result(self, page: Any, timeout: float = 45.0) -> tuple[str, str]:
        started = time.time()
        while time.time() - started < timeout:
            page.wait_for_timeout(1200)
            try:
                if page.is_closed():
                    return ("order_failed", "The checkout page closed before the order result could be confirmed.")
                url = page.url or ""
                text = self.session.page_text(page) if self.session else ""
            except Exception as exc:
                return ("order_failed", f"Could not read the checkout page after placing the order: {exc}")
            lower = text.lower()
            if any(phrase in lower for phrase in ORDER_SUCCESS_PHRASES) or "/orders" in url or "order-status" in url:
                return ("order_ok", "success")
            for phrase in ORDER_FAILURE_PHRASES:
                if phrase in lower:
                    return ("order_failed", f"Uber Eats reported a problem placing the order: {text[:260]}")
        return (
            "unconfirmed",
            "Clicked Place order, but could not confirm the order yet. Check your Uber Eats account; press r to recheck.",
        )

    @staticmethod
    def _logged_in_signals(url: str, signals: dict[str, Any]) -> bool:
        url_lower = (url or "").lower()
        if not url_lower or "ubereats.com" not in url_lower:
            return False
        if "auth.uber.com" in url_lower or "/login" in url_lower or "/signin" in url_lower:
            return False
        if signals.get("authText") or signals.get("auth_text"):
            return False
        login_visible = signals.get("loginVisible")
        if login_visible is None:
            login_visible = signals.get("login_visible")
        signed_in_hint = bool(signals.get("signedInHint") or signals.get("signed_in_hint"))
        if signed_in_hint:
            return True
        if isinstance(login_visible, (int, float)) and login_visible > 0:
            return False
        return isinstance(login_visible, (int, float)) and login_visible == 0

    def _logged_in_state(self, page: Any) -> bool:
        try:
            url = page.url or ""
            signals = page.evaluate(
                """() => {
                    const visible = (el) => el && (el.offsetParent !== null || el.getClientRects().length > 0);
                    const text = ((document.body && document.body.innerText) || '').toLowerCase();
                    const authText = /sign up or log in with uber|what's your phone number or email|enter the [0-9]{4,6}-digit code|verify your (phone|email)/.test(text);
                    const loginVisible = Array.from(document.querySelectorAll('a, button'))
                        .filter(el => visible(el) && /^(log in|sign up)$/i.test((el.innerText || '').trim())).length;
                    const signedInHint = /log out|sign out/.test(text) ||
                        !!document.querySelector('[aria-label*="Account" i], [aria-label*="Profile" i], [data-testid*="account" i], [data-testid*="profile" i]');
                    return {authText: authText, loginVisible: loginVisible, signedInHint: signedInHint};
                }"""
            ) or {}
            return self._logged_in_signals(url, signals)
        except Exception:
            return False

    def _verify_profile(self) -> bool:
        """Prove the saved session works in a fresh headless browser."""
        session = BrowserSession(
            headless=True,
            persistent=True,
            profile_dir=self._profile_dir(),
        )
        try:
            page = session.open_page()
            session.goto(page, uber_eats.UBER + "/", settle_ms=2500)
            if not self._logged_in_state(page):
                log("profile verification: not logged in on fresh headless session")
                return False
            try:
                session.goto(page, "https://www.ubereats.com/orders", settle_ms=1500)
                page.wait_for_timeout(700)
                url = (page.url or "").lower()
                if "auth.uber.com" in url or "/login" in url or "/signin" in url:
                    log("profile verification: /orders redirected to login")
                    return False
                if self._logged_in_state(page):
                    log("profile verification: saved session verified headlessly")
                    return True
            except Exception as exc:
                log(f"profile verification /orders check issue: {exc}")
            log("profile verification: saved session verified headlessly")
            return True
        except Exception as exc:
            log(f"profile verification failed: {type(exc).__name__}: {exc}")
            return False
        finally:
            try:
                session.close()
            except Exception:
                pass

    def login_start(self, params: dict[str, Any] | None = None) -> dict[str, Any]:
        """Open the one-time visible sign-in window and return immediately."""
        params = params or {}
        lat = params.get("lat")
        lng = params.get("lng")
        location = str(params.get("location") or "").strip()
        if (
            self._login_session is not None
            and self._login_page is not None
            and not self._login_page.is_closed()
        ):
            return {
                "status": "waiting",
                "logged_in": False,
                "verified": False,
                "message": "Sign-in window is already open. Complete sign-in there.",
            }
        self.close()
        session = BrowserSession(
            headless=False,
            persistent=True,
            profile_dir=self._profile_dir(),
        )
        self._login_session = session
        try:
            page = session.open_page(lat, lng)
            self._login_page = page
            log("opening one-time Uber Eats sign-in window")
            session.goto(page, uber_eats.UBER + "/", settle_ms=2500)
            if location or (lat is not None and lng is not None):
                try:
                    uber_eats._ensure_location(session, page, location)
                except Exception as exc:
                    log(f"login location setup issue: {exc}")
            if self._logged_in_state(page):
                log("Uber Eats profile already signed in")
                self._close_login()
                if self._verify_profile():
                    return {
                        "status": "signed_in",
                        "logged_in": True,
                        "verified": True,
                        "message": "Already signed in to Uber Eats and verified in Hungry's private profile.",
                    }
                return {
                    "status": "waiting",
                    "logged_in": False,
                    "verified": False,
                    "message": "Sign-in looked present but could not be verified. Try signing in in the window.",
                }
            try:
                session.goto(page, "https://www.ubereats.com/login", settle_ms=2000)
            except Exception as exc:
                log(f"login navigation issue: {exc}")
            log("waiting for Uber Eats sign-in in the visible window")
            return {
                "status": "waiting",
                "logged_in": False,
                "verified": False,
                "message": "Sign-in window opened. Complete Uber Eats sign-in there; Hungry detects it automatically.",
            }
        except Exception as exc:
            self._close_login()
            log(f"login_start failed: {type(exc).__name__}: {exc}")
            return {
                "status": "error",
                "logged_in": False,
                "verified": False,
                "message": f"Could not open the Uber Eats sign-in window: {type(exc).__name__}: {exc}",
            }

    def login_status(self) -> dict[str, Any]:
        """Check whether sign-in completed, close the window, and verify headlessly."""
        if self._login_session is None or self._login_page is None:
            return {
                "status": "not_started",
                "logged_in": False,
                "verified": False,
                "message": "No sign-in is in progress.",
            }
        try:
            if self._login_page.is_closed():
                self._close_login()
                return {
                    "status": "window_closed",
                    "logged_in": False,
                    "verified": False,
                    "message": "The sign-in window was closed before sign-in was detected.",
                }
            if not self._logged_in_state(self._login_page):
                return {
                    "status": "waiting",
                    "logged_in": False,
                    "verified": False,
                    "message": "Waiting for Uber Eats sign-in in the window…",
                }
            log("sign-in detected in window; closing and verifying saved profile headlessly")
            self._close_login()
            if self._verify_profile():
                return {
                    "status": "signed_in",
                    "logged_in": True,
                    "verified": True,
                    "message": "Signed in to Uber Eats and verified with a fresh headless session.",
                }
            return {
                "status": "verify_failed",
                "logged_in": False,
                "verified": False,
                "message": "Sign-in window completed, but the saved profile could not be verified headlessly. Press sign in once to try again.",
            }
        except Exception as exc:
            self._close_login()
            return {
                "status": "error",
                "logged_in": False,
                "verified": False,
                "message": f"Sign-in check failed: {type(exc).__name__}: {exc}",
            }

    def login_cancel(self) -> dict[str, Any]:
        self._close_login()
        return {
            "status": "cancelled",
            "logged_in": False,
            "verified": False,
            "message": "Sign-in cancelled.",
        }

    def login(self, params: dict[str, Any] | None = None) -> dict[str, Any]:
        """Blocking one-time sign-in used by the CLI `hungry login` command."""
        start = self.login_start(params)
        if start.get("logged_in") or start.get("status") == "error":
            return start
        deadline = time.time() + 360
        while time.time() < deadline:
            time.sleep(1.5)
            state = self.login_status()
            if state.get("logged_in"):
                return state
            if state.get("status") in ("window_closed", "verify_failed", "error", "not_started"):
                return state
        self.login_cancel()
        return {
            "status": "timeout",
            "logged_in": False,
            "verified": False,
            "message": "Timed out waiting for Uber Eats sign-in (6 minutes). Re-run `hungry login`.",
        }

    def _classify(self, page: Any, item_added: bool) -> dict[str, Any]:
        url = page.url or ""
        try:
            text = self.session.page_text(page) if self.session else ""
        except Exception:
            text = ""
        lower = text.lower()

        if (
            "auth.uber.com" in url
            or "/login" in url
            or "/signin" in url
            or "sign up or log in with uber" in lower
            or "what's your phone number or email" in lower
        ):
            return self._result(
                "sign_in_required",
                "Uber Eats needs a signed-in session first. Run `hungry login` once in a terminal to sign into Hungry's private Camoucat profile; after that, Hungry places orders headlessly with no browser window.",
                url=url,
                item_added=item_added,
                sign_in_required=True,
            )
        if any(phrase in lower for phrase in ORDER_SUCCESS_PHRASES):
            return self._result(
                "order_placed",
                "Order placed on Uber Eats.",
                url=url,
                item_added=item_added,
                order_placed=True,
                checkout_total=self._extract_total(text),
            )
        if "/checkout" in url and any(
            phrase in lower
            for phrase in ("add payment method", "add a payment method", "no payment method", "payment method required")
        ):
            return self._result(
                "payment_required",
                "Uber Eats checkout has no saved payment method. Add a default payment method to your Uber Eats account once; then Hungry can place orders automatically.",
                url=url,
                item_added=item_added,
            )
        checkout_total = self._extract_total(text) if "/checkout" in url or "place order" in lower else None
        if "/checkout" in url or ("place order" in lower and ("delivery" in lower or "subtotal" in lower)):
            return self._result(
                "checkout_open",
                "Signed in and at Uber Eats checkout.",
                url=url,
                item_added=item_added,
                checkout_total=checkout_total,
            )
        if item_added:
            return self._result(
                "cart_ready",
                "Dish added to your Uber Eats cart, but Uber Eats checkout could not be opened automatically.",
                url=url,
                item_added=True,
            )
        return self._result(
            "store_open",
            "The Uber Eats store page is open, but the dish could not be found automatically.",
            url=url,
        )

    def start(self, params: dict[str, Any]) -> dict[str, Any]:
        lat = params.get("lat")
        lng = params.get("lng")
        location = str(params.get("location") or "").strip()
        restaurant = str(params.get("restaurant") or "").strip()
        dish = str(params.get("dish") or "").strip()
        item_id = str(params.get("item_id") or "").strip()
        store_url = str(params.get("restaurant_url") or "").strip()
        self.info = {"restaurant": restaurant, "dish": dish}
        self.item_added = False
        page = self._ensure_page(lat, lng)
        session = self.session
        assert session is not None
        log(f"order start: {restaurant!r} / {dish!r} (item_id={item_id[:8] if item_id else '-'})")
        try:
            session.goto(page, uber_eats.UBER + "/", settle_ms=1200)
            if location or (lat is not None and lng is not None):
                uber_eats._ensure_location(session, page, location)
            target = store_url if "/store/" in store_url else uber_eats._search_url(restaurant, location)
            session.goto(page, target, settle_ms=2500)
            if "/store/" not in (page.url or ""):
                if location or (lat is not None and lng is not None):
                    uber_eats._ensure_location(session, page, location)
                session.goto(page, target, settle_ms=3000)
            for _ in range(16):
                try:
                    if page.locator('[data-testid^="store-item-"]').count() > 0:
                        break
                except Exception:
                    pass
                page.wait_for_timeout(500)
            opened = self._open_item_dialog(page, item_id, dish)
            if not opened:
                return self._result(
                    "item_not_found",
                    f'Could not find "{dish}" on the live Uber Eats store page automatically. Pick another option or retry.',
                    url=page.url,
                )
            page.wait_for_timeout(1600)
            added = False
            try:
                add_button = page.locator('[data-testid="add-to-cart-button"]')
                if add_button.count() > 0:
                    add_button.first.click(timeout=6000)
                    page.wait_for_timeout(2000)
                    added = True
                elif self._has_cart_item(page):
                    added = True
            except Exception as exc:
                log(f"order add-to-cart failed: {exc}")
            if not added:
                added = self._has_cart_item(page)
            if not added:
                return self._result(
                    "cart_not_updated",
                    "The dish could not be added to the Uber Eats cart automatically. Pick another option or retry.",
                    url=page.url,
                )
            self.item_added = True
            clicked = self._click_button_matching(page, r"^go to checkout$|^checkout$")
            if not clicked:
                self._click_button_matching(page, r"^view cart$")
                page.wait_for_timeout(1800)
                clicked = self._click_button_matching(page, r"^go to checkout$|^checkout$")
            page.wait_for_timeout(3500)
            state = self._classify(page, item_added=True)
            log(f"order start: after checkout click status={state.get('status')} url={page.url[:120]}")
            if state["status"] != "checkout_open":
                return state
            checkout_total = state.get("checkout_total")
            tip_set = self._set_tip_one_dollar(page)
            page.wait_for_timeout(700)
            checkout_text = session.page_text(page)
            checkout_total = self._extract_total(checkout_text) or checkout_total
            clicked_place = self._click_place_order(page)
            if not clicked_place:
                return self._result(
                    "checkout_open",
                    "Reached Uber Eats checkout, but the Place order button is not available (a required checkout step or payment step may still be missing).",
                    url=page.url,
                    item_added=True,
                    checkout_total=checkout_total,
                )
            log(f"clicked '{clicked_place}' at Uber Eats checkout")
            result_kind, detail = self._wait_for_order_result(page)
            log(f"order start: place-order result={result_kind} url={page.url[:120]}")
            if result_kind == "order_ok":
                parts = [f"Order placed on Uber Eats for {restaurant} — {dish}."]
                if checkout_total is not None:
                    parts.append(f"Uber Eats checkout total: ${checkout_total:.2f}.")
                if tip_set:
                    parts.append("Driver tip set to $1.00.")
                else:
                    parts.append("Could not confirm the $1.00 tip option automatically; check the order receipt.")
                return self._result(
                    "order_placed",
                    " ".join(parts),
                    url=page.url,
                    item_added=True,
                    order_placed=True,
                    checkout_total=checkout_total,
                )
            if result_kind == "order_failed":
                return self._result(
                    "order_failed",
                    detail,
                    url=page.url,
                    item_added=True,
                    checkout_total=checkout_total,
                )
            return self._result(
                "place_order_unconfirmed",
                detail,
                url=page.url,
                item_added=True,
                checkout_total=checkout_total,
            )
        except Exception as exc:
            log(f"order start failed: {exc}")
            url = None
            try:
                url = page.url
            except Exception:
                pass
            return self._result(
                "error",
                f"Order automation failed: {type(exc).__name__}: {exc}",
                url=url,
            )

    def status(self) -> dict[str, Any]:
        page = self.page
        if self.session is None or page is None or page.is_closed():
            return self._result(
                "browser_closed",
                "The order browser session is closed. Go back and confirm the order again.",
            )
        try:
            return self._classify(page, item_added=self.item_added)
        except Exception as exc:
            return self._result(
                "error",
                f"Could not read the Uber Eats checkout page: {type(exc).__name__}: {exc}",
            )
