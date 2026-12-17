import json
import os
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

from hungry_scraper import cache
from hungry_scraper.server import _find_menu_item


class CacheTests(unittest.TestCase):
    def test_30_day_expiry(self):
        with tempfile.TemporaryDirectory() as td:
            with mock.patch.dict(os.environ, {"HUNGRY_CACHE_DIR": td}):
                os.environ.pop("HUNGRY_CACHE_DAYS", None)
                cache.set("menu", "store:/x", {"items": [{"name": "Pizza", "price": 10.0}]})
                hit = cache.get("menu", "store:/x")
                self.assertIsNotNone(hit)
                self.assertEqual(hit[0]["items"][0]["price"], 10.0)

                path = cache._path("menu", "store:/x")
                payload = json.loads(path.read_text(encoding="utf-8"))

                # 29 days old: still fresh under the default 30-day TTL.
                payload["cached_at"] = time.time() - 29 * 86_400
                path.write_text(json.dumps(payload), encoding="utf-8")
                self.assertIsNotNone(cache.get("menu", "store:/x"))

                # 31 days old: expired and removed.
                payload["cached_at"] = time.time() - 31 * 86_400
                path.write_text(json.dumps(payload), encoding="utf-8")
                self.assertIsNone(cache.get("menu", "store:/x"))
                self.assertFalse(path.exists())

    def test_corrupt_entry_is_ignored(self):
        with tempfile.TemporaryDirectory() as td:
            with mock.patch.dict(os.environ, {"HUNGRY_CACHE_DIR": td}):
                path = cache._path("reviews", "bad")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("{not json", encoding="utf-8")
                self.assertIsNone(cache.get("reviews", "bad"))

    def test_cache_disabled_when_days_zero(self):
        with tempfile.TemporaryDirectory() as td:
            with mock.patch.dict(
                os.environ, {"HUNGRY_CACHE_DIR": td, "HUNGRY_CACHE_DAYS": "0"}
            ):
                cache.set("menu", "store:/x", {"items": [1]})
                self.assertIsNone(cache.get("menu", "store:/x"))
                self.assertEqual(list(Path(td).rglob("*.json")), [])

    def test_custom_ttl_days(self):
        with tempfile.TemporaryDirectory() as td:
            with mock.patch.dict(
                os.environ, {"HUNGRY_CACHE_DIR": td, "HUNGRY_CACHE_DAYS": "7"}
            ):
                cache.set("search", "pizza|home", {"restaurants": [{"name": "X"}]})
                path = cache._path("search", "pizza|home")
                payload = json.loads(path.read_text(encoding="utf-8"))
                payload["cached_at"] = time.time() - 8 * 86_400
                path.write_text(json.dumps(payload), encoding="utf-8")
                self.assertIsNone(cache.get("search", "pizza|home"))

    def test_append_note_preserves_existing(self):
        data = {"note": "Bot check page", "items": []}
        out = cache.append_note(data, "Served from 30-day menu cache (saved 2h ago).")
        self.assertIn("Bot check page", out["note"])
        self.assertIn("Served from 30-day menu cache", out["note"])
        self.assertEqual(data["note"], "Bot check page")

    def test_describe_age(self):
        now = time.time()
        self.assertTrue(cache.describe_age(now - 120).endswith("m ago"))
        self.assertIn("h ago", cache.describe_age(now - 3 * 3600))
        self.assertIn("days ago", cache.describe_age(now - 4 * 86_400))

    def test_menu_item_match_prefers_item_id(self):
        items = [
            {"item_id": "a", "name": "Cheese Pizza", "price": 20.0},
            {"item_id": "b", "name": "Pepperoni Pizza", "price": 21.0},
        ]
        self.assertEqual(_find_menu_item(items, "b", "Cheese Pizza")["item_id"], "b")
        self.assertEqual(_find_menu_item(items, "missing", "Pepperoni Pizza")["item_id"], "b")
        self.assertIsNone(_find_menu_item(items, "missing", "Sushi Roll"))


if __name__ == "__main__":
    unittest.main()
