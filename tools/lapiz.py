#!/usr/bin/env python3
"""La fuente con el lápiz que cierra la ficha de una cita.

    uv run --no-project --with fonttools --with skia-pathops python tools/lapiz.py apps/t4/fuentes/lapiz.ttf

Una ficha de Rune lleva un solo dibujo, adelante. El lápiz va entonces como una letra al final del
nombre, con las medidas de `ContextChip.tsx` de T3: 0,85em, y 0,37em antes. El trazo es `pencil` de Lucide
(ISC).
"""

import sys
from fontTools.fontBuilder import FontBuilder
from fontTools.svgLib.path import parse_path
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.pens.cu2quPen import Cu2QuPen
import pathops
D=["M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z","m15 5 4 4"]
EM=1000; lado=.85*EM; k=lado/24
antes=(.2+.17+.075)*EM; medio=.35*EM
todo=pathops.Path()
for d in D:
    p=pathops.Path(); parse_path(d,p.getPen())
    p.stroke(2,pathops.LineCap.ROUND_CAP,pathops.LineJoin.ROUND_JOIN,4)
    p.convertConicsToQuads(); todo.addPath(p)
todo.simplify(fix_winding=True)
g=TTGlyphPen(None)
todo.draw(TransformPen(Cu2QuPen(g,1.0,reverse_direction=False),(k,0,0,-k,antes,medio+12*k)))
nada=TTGlyphPen(None).glyph()
fb=FontBuilder(EM,isTTF=True)
fb.setupGlyphOrder([".notdef","lapiz"]); fb.setupCharacterMap({0xE3A1:"lapiz"})
fb.setupGlyf({".notdef":nada,"lapiz":g.glyph()})
fb.setupHorizontalMetrics({".notdef":(500,0),"lapiz":(int(1.37*EM),int(antes))})
fb.setupHorizontalHeader(ascent=800,descent=-200)
fb.setupNameTable({"familyName":"T4 Lapiz","styleName":"Regular"})
fb.setupOS2(sTypoAscender=800,sTypoDescender=-200,usWinAscent=800,usWinDescent=200); fb.setupPost()
fb.save(sys.argv[1])
