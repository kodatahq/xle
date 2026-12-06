#!/usr/bin/env python3
"""Writes bench/charts/jetbrains-mono-glyphs.json: JetBrains Mono outlines for the README SVGs.

GitHub shows repo SVGs as images, which cannot load web fonts, so make-charts.mjs draws text as
outlines from this table. Run it only to change the font or the character set:

  pip install fonttools
  python3 bench/charts/make-glyphs.py path/to/JetBrainsMono[wght].ttf

The font is JetBrains Mono (SIL Open Font License 1.1, site/public/fonts/OFL.txt).
"""
import json, sys
from pathlib import Path
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.roundingPen import RoundingPen

CHARS = [chr(c) for c in range(0x20, 0x7F)] + list('·–—×’→✓')
WEIGHTS = [400, 700, 800]

def main(src):
    out = {'font': 'JetBrains Mono', 'license': 'SIL Open Font License 1.1', 'unitsPerEm': None, 'weights': {}}
    for w in WEIGHTS:
        f = instantiateVariableFont(TTFont(src), {'wght': w})
        out['unitsPerEm'] = f['head'].unitsPerEm
        cmap, gs, hmtx = f.getBestCmap(), f.getGlyphSet(), f['hmtx']
        glyphs = {}
        for ch in CHARS:
            name = cmap.get(ord(ch))
            if name is None:
                continue
            pen = SVGPathPen(gs)
            # Font units are y-up; flip to SVG's y-down here so the charts need no transform.
            gs[name].draw(RoundingPen(TransformPen(pen, (1, 0, 0, -1, 0, 0))))
            glyphs[ch] = [hmtx[name][0], pen.getCommands()]
        out['weights'][str(w)] = glyphs
    dest = Path(__file__).with_name('jetbrains-mono-glyphs.json')
    dest.write_text(json.dumps(out, ensure_ascii=False, separators=(',', ':')) + '\n')
    print(f'wrote {dest.name}: {len(CHARS)} characters x {len(WEIGHTS)} weights')

if __name__ == '__main__':
    main(sys.argv[1])
