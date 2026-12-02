# Skin kit geometry (`kit.json`)

`kit.json` is the flat 3M skin kit the Skin Maker prints and cuts: a face plate, two trackpad
squares and an optional back plate, 1:1 in millimetres. It comes from Valve's Steam Controller
CAD (CC BY-NC-SA 4.0) through the Studio's model (`models/steam_controller.glb`) and is
flattened from the model's surface. Unofficial; not affiliated with Valve.

## Format (`version: 2`)

Kit coordinates are millimetres, y up, origin at the bottom-left of the sheet.

| field | meaning |
|---|---|
| `size_mm` | Default sheet (face plate + trackpads), including 6 mm margins. |
| `size_mm_all` | Sheet with every optional piece (the back plate sits above the default layout). |
| `clearance_mm` | Default opening gap (0.5). |
| `clearances_mm` | Pre-baked opening gaps: `[0.3, 0.5, 0.8]`. |
| `pieces[].cut` | Cut rings at the default gap: `[outer, hole, hole, ...]`, each closed. |
| `pieces[].cuts` | `{ "0.3": rings, "0.5": rings, "0.8": rings }` for pieces with openings. The outer ring is the same in each. |
| `pieces[].bleed` | Art area: the outer edge + 2 mm. Art floods the openings; the cut removes them. |
| `pieces[].pos` / `uv` / `faces` | The piece's surface mesh: model positions in metres and the same vertices flat in kit mm. `bakeLook` draws designs through it. |
| `pieces[].to_front` | Trackpads: an affine from this piece's mm to the face plate's mm, so the art continues. |
| `pieces[].openings` | Per opening: the true edge and the cut size on the sheet (for display and spec sheets). |
| `pieces[].optional` | `true` for the back plate. |
| `pieces[].stats` | Size, area, stretch, the narrowest webs. |

The extra fields are additive, so older readers that only know `cut` still work.
`skinmaker/bake.js` `kitView(kit, { back, clearance })` swaps in the chosen `cuts`.

## How the openings are made
- **True opening edge.** Each opening's true edge is the exact CAD seam where the shell meets the
  input (the button, D-pad, stick lip or trackpad). It's a boundary loop of the model's `Body` mesh.
  The sticks are perfect circles, Ø18.927 mm.
- **Cut line.** The cut line is that edge offset outward **along the controller's surface** by the
  gap. It is traced on the flattened mesh through the same 3D → flat map as the art, so cut and art
  can't drift apart, and nothing is grown or re-derived in 2D.
- **Verification.**
  - Every cut point is mapped from the sheet back onto the 3D surface, and its on-surface
    (geodesic) distance to the CAD edge is measured.
  - At 0.5 mm, the worst deviation is 0.015 mm (on the curved stick lips) and the typical one
    is under 0.001 mm.
  - On the controller the stick cuts are circles, Ø19.81 mm at 0.5 mm. On the sheet they're very
    slightly oval (19.46 × 18.93 mm), because the vinyl stretches up to ~12% over the raised lip
    below each stick.
- **Outer edge.** The outer edge is where the shell turns more than 50° away, smoothed and pulled
  0.3 mm inside.
- **Webs.** The narrowest strip of vinyl is 2.67 mm (between A and X at 0.5 mm; 2.07 mm at 0.8 mm).

## Exported files (Skin Maker → Export)
- **`*_cut_mm.svg`**: cut lines only, in mm. It has absolute coordinates (no transforms),
  `width`/`height` in mm and a `viewBox` of the same size, one path per piece (outer edge +
  openings, even-odd), and a hairline magenta stroke on the `CutContour` layer with no fill.
- **`*_cut_72dpi.svg`, `*_cut_96dpi.svg`**: the same in px at 72 or 96 px per inch, for importers
  that ignore units.
- **`*_cut.dxf`**: R12 (AC1009), mm (`$INSUNITS` 4, `$MEASUREMENT` 1), closed polylines on layer
  `CUT`.
- **`*_print_and_cut.pdf`**: art at 1:1 plus `CutContour` spot-colour vector paths, for print
  shops and RIPs.
- **`*_print_and_cut.svg`**: the same as an SVG, with the art **embedded** (data URI), so the file
  is self-contained.
- **`*_test_print.svg`**: a 1:1 paper test with a 50 mm bar and a 25.4 mm square.

## Paper test
1. Print the test page at **100% / Actual size** (never "fit to page").
2. Measure the bar (50.0 mm) and the square (25.4 mm). If they're off, fix the print scaling first.
3. Cut out the face plate and its openings with a craft knife and lay it on the controller. Each
   opening should show an even gap to its button. Paper can't stretch over the stick lips, so judge
   the positions there, not the fit.

## Cutter import notes
Always check the kit's width after import. The default kit is 205.43 mm (8.09 in).

| software | use | notes |
|---|---|---|
| Inkscape, Illustrator, CorelDRAW, LightBurn | `_cut_mm.svg` | These honour mm. |
| Silhouette Studio Designer Edition+ | `_cut_72dpi.svg` | Silhouette documents 72 DPI for SVG size. |
| Silhouette Studio Basic | `_cut.dxf` | Basic can't open SVG. DXF has no size in Silhouette, so check and type the width. |
| Cricut Design Space (desktop) | `_cut_mm.svg`, else `_cut_72dpi.svg` | Cricut doesn't document how it reads SVG units. Check the width and type it in if needed. DXF also works on desktop. |
| Print-and-cut shops / RIPs | `_print_and_cut.pdf` | They read the `CutContour` spot colour. |

Wrap films are PVC: cut with a blade, never a laser.
