"""Disk cache for scraped restaurants, menus and reviews.

Entries live under ``~/.hungry/cache`` (override with ``HUNGRY_CACHE_DIR``) and
expire after 30 days by default (override with ``HUNGRY_CACHE_DAYS``).
Set ``HUNGRY_CACHE_DAYS=0`` to disable caching entirely.
"""

from __future__ import annotations

import hashlib
import json
import os
import tempfile
import time
from pathlib import Path
from typing import Any

DEFAULT_TTL_DAYS = 30.0


def cache_dir() -> Path:
    raw = os.environ.get("HUNGRY_CACHE_DIR", "").strip()
    return Path(raw).expanduser() if raw else Path.home() / ".hungry" / "cache"


def ttl_seconds() -> float:
    raw = os.environ.get("HUNGRY_CACHE_DAYS", "").strip()
    try:
        days = float(raw) if raw else DEFAULT_TTL_DAYS
    except ValueError:
        days = DEFAULT_TTL_DAYS
    if days <= 0:
        return 0.0
    return days * 86_400.0


def normalize_key(*parts: Any) -> str:
    return "|".join(" ".join(str(part or "").lower().split()) for part in parts)


def _path(namespace: str, key: str) -> Path:
    digest = hashlib.sha256(f"{namespace}|{key}".encode("utf-8")).hexdigest()
    return cache_dir() / namespace / f"{digest}.json"


def get(namespace: str, key: str) -> tuple[Any, float] | None:
    """Return (data, cached_at_epoch) or None when missing/expired/corrupt."""
    if ttl_seconds() <= 0:
        return None
    path = _path(namespace, key)
    try:
        payload = json.loads(path.read_text(encoding="utf-8"))
    except Exception:
        return None
    if not isinstance(payload, dict):
        return None
    try:
        cached_at = float(payload.get("cached_at") or 0)
    except (TypeError, ValueError):
        return None
    if cached_at <= 0 or time.time() - cached_at > ttl_seconds():
        try:
            path.unlink(missing_ok=True)
        except Exception:
            pass
        return None
    return payload.get("data"), cached_at


def set(namespace: str, key: str, data: Any) -> None:  # noqa: A001 - small module namespace
    if ttl_seconds() <= 0 or data is None:
        return
    path = _path(namespace, key)
    tmp_name: str | None = None
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        payload = {
            "cached_at": time.time(),
            "namespace": namespace,
            "key": key,
            "data": data,
        }
        fd, tmp_name = tempfile.mkstemp(dir=str(path.parent), suffix=".tmp")
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            json.dump(payload, handle, ensure_ascii=False)
        os.replace(tmp_name, path)
        tmp_name = None
    except Exception:
        if tmp_name:
            try:
                os.unlink(tmp_name)
            except Exception:
                pass


def describe_age(cached_at: float) -> str:
    age = max(0.0, time.time() - cached_at)
    if age < 3600:
        return f"{int(age // 60)}m ago"
    if age < 86_400:
        return f"{int(age // 3600)}h ago"
    days = age / 86_400.0
    if days < 10:
        return f"{days:.1f} days ago"
    return f"{int(days)} days ago"


def append_note(data: dict[str, Any], extra: str) -> dict[str, Any]:
    """Append a note without dropping the original scraped note."""
    out = dict(data)
    existing = out.get("note")
    if existing and isinstance(existing, str) and existing.strip():
        if extra not in existing:
            out["note"] = f"{existing.strip()} | {extra}"
    else:
        out["note"] = extra
    return out


def clear(namespace: str | None = None) -> int:
    base = cache_dir() / namespace if namespace else cache_dir()
    if not base.exists():
        return 0
    removed = 0
    for path in base.rglob("*.json"):
        try:
            path.unlink()
            removed += 1
        except Exception:
            pass
    return removed
