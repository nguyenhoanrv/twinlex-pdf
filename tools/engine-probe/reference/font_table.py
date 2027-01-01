"""Writes the font table the probe needs (BabelDOC's metadata after Twinlex's trimming) to the file given as argument."""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "packages/core/src"))

import twinlex  # noqa: E402, F401
from babeldoc.assets.embedding_assets_metadata import EMBEDDING_FONT_METADATA, get_font_family  # noqa: E402

KEYS = ("font_name", "ascent", "descent", "encoding_length", "sha3_256")
family = get_font_family("vi")
names = list(dict.fromkeys(n for group in ("normal", "script", "fallback", "base") for n in family[group]))
table = {"family": family, "fonts": {n: {k: EMBEDDING_FONT_METADATA[n][k] for k in KEYS} for n in names}}
Path(sys.argv[1]).write_text(json.dumps(table, indent=1) + "\n")
