#!/usr/bin/env python3
"""Rebuilds assets/fonts/MaterialSymbolsRounded-subset.ttf from the icons used in src/ui/widgets.rs.

Usage: python3 scripts/build_icon_font.py path/to/MaterialSymbolsRounded[FILL,GRAD,opsz,wght].ttf
(requires `pip install fonttools`)

Material Symbols live in the BMP Private Use Area (U+E000-U+F8FF), which many system fonts
also use (Inter, Nerd Fonts...). To keep the icons when the user picks such a font, the subset
remaps them to the Supplementary Private Use Area-A: U+F0000 + (code point - U+E000).
In the sources, icons are therefore written with that offset (e.g. undo U+E166 -> "\\u{f0166}").
"""
import re, sys
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._c_m_a_p import cmap_format_4, cmap_format_12
from fontTools.varLib import instancer
from fontTools import subset

OFF = 0xF0000 - 0xE000
src = open("src/ui/widgets.rs").read()
used = sorted({int(x, 16) - OFF for x in re.findall(r"\\u\{(f[0-9a-fA-F]{4})\}", src)})
font = instancer.instantiateVariableFont(TTFont(sys.argv[1]), {"FILL": 0, "wght": 400, "GRAD": 0, "opsz": 20})
opts = subset.Options(); opts.layout_features = []; opts.notdef_outline = True; opts.name_IDs = ["*"]
s = subset.Subsetter(opts); s.populate(unicodes=used); s.subset(font)
mapping = {cp + OFF: g for cp, g in font.getBestCmap().items() if 0xE000 <= cp <= 0xF8FF}
t12 = cmap_format_12(12)
t12.platformID, t12.platEncID, t12.reserved, t12.length, t12.language, t12.nGroups = 3, 10, 0, 0, 0, 0
t12.cmap = mapping
t4 = cmap_format_4(4)
t4.platformID, t4.platEncID, t4.language = 3, 1, 0
t4.cmap = {}
font["cmap"].tables = [t4, t12]
font.save("assets/fonts/MaterialSymbolsRounded-subset.ttf")
print(f"{len(used)} icons")
