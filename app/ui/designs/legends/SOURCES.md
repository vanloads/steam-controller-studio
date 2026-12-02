# Button legend sources

The legends in this folder (`*.svg`, `legends.json`) are Valve's own artwork and geometry, traced at 1:1.
None of them is redrawn by hand or set in a font.

| Legend | Source | How it was taken | Confidence |
|---|---|---|---|
| A, B, X, Y | Valve engineering drawing `steam_controller_reference_20260429.pdf`, sheet 1, front view (vector, scale 2:1) | Visible-edge outlines were filled even-odd, mapped to millimetres by fitting the A/B/X/Y/Steam cap circles of the CAD (5.6655 pt/mm, worst residual 0.07 mm), then projected onto each cap's UV frame | High: shape, size and position |
| Steam logo on the Steam button | Same drawing and method. This is the mark exactly as Valve placed it on this button. | as above | High: shape, size and position |
| View, Menu, QAM (···) | Same drawing and method. QAM is projected onto its 15.7° tilted cap. | as above | High: shape, size and position |
| L4, L5, R4, R5 | Valve STEP `SC_solid_stp_20260429.stp`. The letters are modelled faces engraved about 0.26–0.31 mm deep (L4 684/685, L5 650/651, R4 564/565, R5 610/611). | The letter-floor triangles of the Model Lab tessellation (`sandbox/model-lab/work/tess_final.npz`) were projected through the paddle's UV map | High: shape, size, position and depth |

- **Valve CAD package.** <https://gitlab.steamos.cloud/SteamHardware/SteamController> (GitLab project 1464).
  - Download through the API: `/api/v4/projects/1464/repository/files/<file>/raw?ref=main`.
  - © 2026 Valve Corporation. Licensed CC BY-NC-SA 4.0 (non-commercial, attribution, share-alike), and these derived files carry the same licence.
- **Trademarks.** Steam and the Steam logo are trademarks of Valve Corporation.
  - This project is non-commercial, open source and not affiliated with Valve.
  - The Steam logo appears only to show Valve's own controller, unaltered from Valve's own drawing.
  - No Valve fonts are bundled. The letters are outlines from Valve's drawing and CAD, not type.
- **Not from Valve (ASSUMED).** Neither the CAD nor the drawing contains colour.
  - The ink colours in `legends.json` and `../stock.json` are assumed:
    - ABXY: light grey `#b9bcc2`
    - Steam logo: `#c4c7cc`
    - View, Menu and QAM: `#a9acb2`
  - The paddle letters are assumed to be bare engravings with no ink.
- **Also on the real controller, not used here yet.** The drawing's top view (sheet 2) shows L1/R1 on the bumpers and L2/R2 on the triggers.
