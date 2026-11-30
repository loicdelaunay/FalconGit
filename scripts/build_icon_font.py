#!/usr/bin/env python3
"""Rebuilds assets/fonts/MaterialSymbolsRounded-subset.ttf from the icons used in src/ui/widgets.rs.

Usage: python3 scripts/build_icon_font.py path/to/MaterialSymbolsRounded[FILL,GRAD,opsz,wght].ttf
(requires `pip install fonttools`)
"""
import re, sys
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset

src = open("src/ui/widgets.rs").read()
used = sorted({int(x, 16) for x in re.findall(r"\\u\{([0-9a-fA-F]{4})\}", src)})
font = instancer.instantiateVariableFont(TTFont(sys.argv[1]), {"FILL": 0, "wght": 400, "GRAD": 0, "opsz": 20})
opts = subset.Options(); opts.layout_features = []; opts.notdef_outline = True; opts.name_IDs = ["*"]
s = subset.Subsetter(opts); s.populate(unicodes=used); s.subset(font)
font.save("assets/fonts/MaterialSymbolsRounded-subset.ttf")
print(f"{len(used)} icons")
