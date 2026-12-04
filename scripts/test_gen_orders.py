#!/usr/bin/env python3
"""Self-test for `tests/cpp_harness/gen_orders.py`, the generator of games with scripted
human orders (no retail data and no engine): the same seed gives the same games, every
script and faction is dealt, orders encode as the replay reader reads them, the replay
keeps the base's camera and CRC messages and drops its human orders, and the plan and
effect checks work on a made-up start dump and `.who` rows."""

from __future__ import annotations

import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "tests/cpp_harness"))
import gen_orders  # noqa: E402

if __name__ == "__main__":
    gen_orders.self_test()
