#!/usr/bin/env python3
"""Self-test for `tests/cpp_harness/gen_games.py`, the generator of test games (no
retail data and no engine): the same seed gives the same games, the options strings are
well formed, and the replay's end is moved as the engine needs."""

from __future__ import annotations

import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "tests/cpp_harness"))
import gen_games  # noqa: E402

if __name__ == "__main__":
    gen_games.self_test()
