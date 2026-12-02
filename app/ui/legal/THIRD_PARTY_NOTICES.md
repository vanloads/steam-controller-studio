# Third-party notices

Steam Controller Studio (c) 2026 vanloads. The project's own code is licensed **GPL-3.0-only** (see `LICENSE`).
This file lists everything else that ships in the Studio's installer and executable, with its licence,
and carries the licence texts those licences ask us to pass on. It was generated from `cargo metadata`
(Windows x64 target, normal dependencies of the `studio` crate) plus a manual review of `app/ui`.

Contents: 1. Valve material (CC BY-NC-SA 4.0), 2. Trademarks and affiliation, 3. Front-end assets, 4. Rust crates,
5. Not bundled, 6. Compatibility with GPL-3.0, 7. Licence texts.

## 1. Valve material (CC BY-NC-SA 4.0)

The 3D controller model, the button legends and the skin-kit outlines are **adapted from Valve's Steam Controller CAD release**.

- **Original:** Steam Controller CAD package, (c) 2026 Valve Corporation, <https://gitlab.steamos.cloud/SteamHardware/SteamController> (GitLab project 1464).
- **Licence:** Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International (CC BY-NC-SA 4.0), <https://creativecommons.org/licenses/by-nc-sa/4.0/>. Legal code: <https://creativecommons.org/licenses/by-nc-sa/4.0/legalcode>. Valve's notice and the licence text are reproduced in section 7 and in `app/ui/models/LICENSE-valve-cad.txt`.
- **Changes made by Steam Controller Studio** (the statement of changes required by section 3(a)(1)(B) of the licence):
  - `app/ui/models/steam_controller.glb`: Valve's STEP model was tessellated (triangulated), split into named parts (shell, buttons, sticks, trackpads, triggers, paddles) and exported as glTF binary, stored with lossless meshopt compression (`EXT_meshopt_compression`; the decoded data is byte-for-byte the same). Valve's notice is embedded in the file's `asset.copyright` field.
  - `app/ui/designs/legends/*` (`A`, `B`, `X`, `Y`, `Steam`, `View`, `Menu`, `Qam`, `L4`, `L5`, `R4`, `R5`, `legends.json`): the button legends were traced at 1:1 from Valve's engineering drawing and CAD and converted to vector outlines and UV-mapped geometry. See `app/ui/designs/legends/SOURCES.md`. The ink colours are our own assumption, not Valve's.
  - `app/ui/skinkit/kit.json`: a flat 3M vinyl skin kit (face plate, trackpad squares, optional back plate) flattened from the same CAD, with cut rings and clearances added by us.
  - `app/ui/brand/logo-app-icon.svg` and `logo-mark.svg` (and the app icons derived from them): the controller's front silhouette traced from the CAD.
  - The 3D view applies colours, textures and decals to the model at run time (the "designs"); those are our own artwork and do not alter the Valve files.
- **Share-alike:** these adapted files stay under **CC BY-NC-SA 4.0**. They are **not** under the GPL. Anyone who redistributes them must keep the attribution, say they were modified, and pass them on under CC BY-NC-SA 4.0 (or a BY-NC-SA compatible licence).
- **Non-commercial:** because of the "NC" term the Studio must stay free and non-commercial as long as it ships these files. Valve asks anyone who wants to build a commercial product on the Materials to contact Valve first. Skins made with the Skin Maker are for personal, non-commercial use unless Valve agrees otherwise.
- **No endorsement:** the licence does not allow implying that Valve sponsors or endorses this project, and it does not license Valve's trademarks (see section 2).

## 2. Trademarks and affiliation

Steam Controller Studio is an unofficial, open-source fan project. It is **not affiliated with, endorsed, sponsored or approved by Valve Corporation**.
"Steam", the Steam logo, "Steam Deck", "SteamOS" and "Steam Controller" are trademarks and/or registered trademarks of Valve Corporation in the United States and other countries.
They are used here only to name and depict Valve's own hardware and software. The Steam logo appears only as it is printed on the real controller's Steam button, taken unaltered from Valve's own drawing (see section 1).
No Valve fonts, UI artwork or game assets are included; the "SteamOS" look in the app is drawn from scratch. "ViGEmBus" belongs to its authors, "Xbox" and "Windows" to Microsoft, and all other names to their owners.

## 3. Front-end assets (`app/ui`)

| Component | Version | Licence | Copyright | Source |
|---|---|---|---|---|
| three.js (`app/ui/vendor/three.module.min.js`) | r169 | MIT | Copyright 2010-2024 three.js authors | <https://github.com/mrdoob/three.js> |
| three.js addons: `OrbitControls`, `RoomEnvironment`, `RectAreaLightTexturesLib`, `RectAreaLightUniformsLib`, `GLTFLoader`, `BufferGeometryUtils` (`app/ui/vendor/addons/`) | r169 | MIT | Copyright 2010-2024 three.js authors | <https://github.com/mrdoob/three.js/tree/r169/examples/jsm> |
| meshoptimizer JavaScript decoder (`app/ui/vendor/meshopt/meshopt_decoder_reference.js`), reads the compressed 3D model | 1.3.0 | MIT | Copyright 2016-2026 Arseny Kapoulkine | <https://github.com/zeux/meshoptimizer> |
| material-color-utilities (`app/ui/vendor/mcu/`) | as vendored | Apache-2.0 | Copyright 2021 Google LLC | <https://github.com/material-foundation/material-color-utilities> |
| Roboto 400/500/700, Latin subset (`app/ui/vendor/fonts/roboto-latin-*.woff2`) | as vendored (Fontsource build) | Apache-2.0 | Copyright The Roboto Project Authors (Google) | <https://github.com/googlefonts/roboto> |
| Roboto Flex, Latin, variable (`app/ui/vendor/fonts/roboto-flex-latin-full-normal.woff2`) | as vendored (Fontsource build) | SIL OFL 1.1 | Copyright 2017 The Roboto Flex Project Authors | <https://github.com/googlefonts/roboto-flex> |
| Material Symbols Rounded icon font (`app/ui/vendor/fonts/material-symbols-rounded.woff2`) | subset to the icons the app uses (`scripts/icons/build.py`) | Apache-2.0 | Copyright Google LLC | <https://github.com/google/material-design-icons> |
| Steam Controller 3D model, legends, skin kit | see section 1 | CC BY-NC-SA 4.0 | (c) 2026 Valve Corporation | <https://gitlab.steamos.cloud/SteamHardware/SteamController> |
| Designs, pattern images, thumbnails, brand artwork (`app/ui/designs/`, `app/ui/brand/`, app icons) | n/a | GPL-3.0-only (the project's own work), except the Valve-derived parts listed in section 1 | (c) 2026 vanloads | this repository |

Roboto Flex is under the SIL Open Font License. It is bundled as a font file (Fontsource packaging), not sold on its own, and the OFL travels with it: see section 7 and `app/ui/vendor/fonts/ROBOTO_FLEX_LICENSE`.

## 4. Rust crates (254 third-party crates)

Compiled into `studio.exe` (Windows x64). Licence expressions are copied from each crate's `Cargo.toml`. Where a crate offers a choice (for example `MIT OR Apache-2.0`) we use it under the MIT option; the combined work is covered in section 6.
The copyright holders are the crates' listed authors (names only; many newer crates list none, see the repository). The project's own crates (`studio`, `triton-hid`, `vpad`, `haptic-audio`) are GPL-3.0-only.

| Crate | Version | Licence | Authors | Source |
|---|---|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | Jonas Schievink, oyvindln | <https://github.com/oyvindln/adler2> |
| aho-corasick | 1.1.5 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/aho-corasick> |
| alloc-no-stdlib | 3.0.0 | BSD-3-Clause | Daniel Reiter Horn | <https://github.com/dropbox/rust-alloc-no-stdlib> |
| alloc-stdlib | 0.3.0 | BSD-3-Clause | Daniel Reiter Horn | <https://github.com/dropbox/rust-alloc-no-stdlib> |
| anyhow | 1.0.104 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/anyhow> |
| arrayvec | 0.7.8 | MIT OR Apache-2.0 | bluss | <https://github.com/bluss/arrayvec> |
| base64 | 0.23.1 | MIT OR Apache-2.0 | Marshall Pierce | <https://github.com/marshallpierce/rust-base64> |
| bit-set | 0.8.0 | Apache-2.0 OR MIT | Alexis Beingessner | <https://github.com/contain-rs/bit-set> |
| bit-vec | 0.8.0 | Apache-2.0 OR MIT | Alexis Beingessner | <https://github.com/contain-rs/bit-vec> |
| bitflags | 1.3.2 | MIT/Apache-2.0 | The Rust Project Developers | <https://github.com/bitflags/bitflags> |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | The Rust Project Developers | <https://github.com/bitflags/bitflags> |
| block-buffer | 0.12.1 | MIT OR Apache-2.0 | RustCrypto Developers | <https://github.com/RustCrypto/utils> |
| brotli | 9.1.3 | BSD-3-Clause AND MIT | Daniel Reiter Horn, The Brotli Authors | <https://github.com/dropbox/rust-brotli> |
| brotli-decompressor | 6.3.2 | BSD-3-Clause/MIT | Daniel Reiter Horn, The Brotli Authors | <https://github.com/dropbox/rust-brotli-decompressor> |
| bs58 | 0.5.1 | MIT/Apache-2.0 | see repository | <https://github.com/Nullus157/bs58-rs> |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | Lokathor | <https://github.com/Lokathor/bytemuck> |
| byteorder | 1.5.0 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/byteorder> |
| bytes | 1.12.2 | MIT | Carl Lerche, Sean McArthur | <https://github.com/tokio-rs/bytes> |
| camino | 1.2.6 | MIT OR Apache-2.0 | Without Boats, Ashley Williams, Steve Klabnik et al. | <https://github.com/camino-rs/camino> |
| cargo-platform | 0.1.9 | MIT OR Apache-2.0 | see repository | <https://github.com/rust-lang/cargo> |
| cargo_metadata | 0.19.2 | MIT | Oliver Schneider | <https://github.com/oli-obk/cargo_metadata> |
| cfb | 0.14.0 | MIT | Matthew D. Steele | <https://github.com/mdsteele/rust-cfb> |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | Alex Crichton | <https://github.com/rust-lang/cfg-if> |
| chrono | 0.4.45 | MIT OR Apache-2.0 | see repository | <https://github.com/chronotope/chrono> |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | RustCrypto Developers | <https://github.com/RustCrypto/formats> |
| cookie | 0.18.2 | MIT OR Apache-2.0 | Sergio Benitez, Alex Crichton | <https://github.com/SergioBenitez/cookie-rs> |
| core_detect | 1.0.0 | MIT/Apache-2.0 | Thom Chiovoloni | <https://github.com/thomcc/core_detect> |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 | RustCrypto Developers | <https://github.com/RustCrypto/utils> |
| crc32fast | 1.5.5 | MIT OR Apache-2.0 | Sam Rijs, Alex Crichton | <https://github.com/srijs/rust-crc32fast> |
| crossbeam-channel | 0.5.17 | MIT OR Apache-2.0 | see repository | <https://github.com/crossbeam-rs/crossbeam> |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | see repository | <https://github.com/crossbeam-rs/crossbeam> |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | RustCrypto Developers | <https://github.com/RustCrypto/traits> |
| cssparser | 0.37.0 | MPL-2.0 | Simon Sapin | <https://github.com/servo/rust-cssparser> |
| cssparser-macros | 0.7.1 | MPL-2.0 | Simon Sapin | <https://github.com/servo/rust-cssparser> |
| ctor | 1.0.14 | Apache-2.0 OR MIT | Matt Mastracci | <https://github.com/mmastrac/linktime> |
| darling | 0.24.1 | MIT | Ted Driggs | <https://github.com/TedDriggs/darling> |
| darling_core | 0.24.1 | MIT | Ted Driggs | <https://github.com/TedDriggs/darling> |
| darling_macro | 0.24.1 | MIT | Ted Driggs | <https://github.com/TedDriggs/darling> |
| deranged | 0.5.9 | MIT OR Apache-2.0 | Jacob Pratt | <https://github.com/jhpratt/deranged> |
| derive_more | 2.1.1 | MIT | Jelte Fennema | <https://github.com/JelteF/derive_more> |
| derive_more-impl | 2.1.1 | MIT | Jelte Fennema | <https://github.com/JelteF/derive_more> |
| digest | 0.11.3 | MIT OR Apache-2.0 | RustCrypto Developers | <https://github.com/RustCrypto/traits> |
| dirs | 7.0.0 | MIT OR Apache-2.0 | Simon Ochsenreither | <https://codeberg.org/dirs/dirs-rs> |
| dirs-sys | 0.5.0 | MIT OR Apache-2.0 | Simon Ochsenreither | <https://github.com/dirs-dev/dirs-sys-rs> |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | Jane Lusby | <https://github.com/yaahc/displaydoc> |
| dom_query | 0.28.0 | MIT | niklak, importcjj | <https://github.com/niklak/dom_query> |
| dpi | 0.1.2 | Apache-2.0 AND MIT | see repository | <https://github.com/rust-windowing/winit> |
| dtoa | 1.0.11 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/dtoa> |
| dtoa-short | 0.3.5 | MPL-2.0 | Xidorn Quan | <https://github.com/upsuper/dtoa-short> |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | Kornel | <https://gitlab.com/kornelski/dunce> |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/dyn-clone> |
| encoding_rs | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | Henri Sivonen | <https://github.com/hsivonen/encoding_rs> |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | see repository | <https://github.com/indexmap-rs/equivalent> |
| erased-serde | 0.4.11 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/erased-serde> |
| extended | 0.1.0 | MIT | Dietrich Epp | <https://github.com/depp/extended-rs> |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | Stjepan Glavina | <https://github.com/smol-rs/fastrand> |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | The image-rs Developers | <https://github.com/image-rs/fdeflate> |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | Alex Crichton, Josh Triplett | <https://github.com/rust-lang/flate2-rs> |
| fnv | 1.0.7 | Apache-2.0 / MIT | Alex Crichton | <https://github.com/servo/rust-fnv> |
| foldhash | 0.2.0 | Zlib | Orson Peters | <https://github.com/orlp/foldhash> |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 | The rust-url developers | <https://github.com/servo/rust-url> |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | The Rand Project Developers | <https://github.com/rust-random/getrandom> |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | The Rand Project Developers | <https://github.com/rust-random/getrandom> |
| glob | 0.3.4 | MIT OR Apache-2.0 | The Rust Project Developers | <https://github.com/rust-lang/glob> |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | see repository | <https://github.com/rust-lang/hashbrown> |
| hashbrown | 0.12.3 | MIT OR Apache-2.0 | Amanieu d'Antras | <https://github.com/rust-lang/hashbrown> |
| heck | 0.5.0 | MIT OR Apache-2.0 | see repository | <https://github.com/withoutboats/heck> |
| hex | 0.4.3 | MIT OR Apache-2.0 | KokaKiwi | <https://github.com/KokaKiwi/rust-hex> |
| hidapi | 2.6.7 | MIT | Roland Ruckerbauer, Osspial, Artyom Pavlov et al. | <https://github.com/ruabmbua/hidapi-rs> |
| html5ever | 0.39.0 | MIT OR Apache-2.0 | The html5ever Project Developers | <https://github.com/servo/html5ever> |
| http | 1.5.0 | MIT OR Apache-2.0 | Alex Crichton, Carl Lerche, Sean McArthur | <https://github.com/hyperium/http> |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 | RustCrypto Developers | <https://github.com/RustCrypto/hybrid-array> |
| ico | 0.6.0 | MIT | Matthew D. Steele | <https://github.com/mdsteele/rust-ico> |
| icu_collections | 2.4.0 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| icu_locale_core | 2.4.0 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| icu_normalizer | 2.4.0 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| icu_properties | 2.4.0 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| icu_properties_data | 2.4.0 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| icu_provider | 2.4.0 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| ident_case | 1.0.1 | MIT/Apache-2.0 | Ted Driggs | <https://github.com/TedDriggs/ident_case> |
| idna | 1.1.0 | MIT OR Apache-2.0 | The rust-url developers | <https://github.com/servo/rust-url/> |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | The rust-url developers | <https://github.com/hsivonen/idna_adapter> |
| indexmap | 1.9.3 | Apache-2.0 OR MIT | see repository | <https://github.com/bluss/indexmap> |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | see repository | <https://github.com/indexmap-rs/indexmap> |
| infer | 0.22.0 | MIT | Bojan | <https://github.com/bojand/infer> |
| itoa | 1.0.19 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/itoa> |
| jiff | 1.0.2 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| jiff | 0.2.46 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| jiff-core | 1.0.1 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| jiff-core | 0.1.8 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| jiff-tzdb | 1.0.0 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| jiff-tzdb | 0.1.10 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| jiff-tzdb-platform | 1.0.0 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| jiff-tzdb-platform | 0.1.3 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/jiff> |
| json-patch | 4.2.0 | MIT/Apache-2.0 | Ivan Dubrov | <https://github.com/idubrov/json-patch> |
| jsonptr | 0.7.1 | MIT OR Apache-2.0 | chance dinkins, André Sá de Mello, Oliver Wangler | <https://github.com/chanced/jsonptr> |
| keyboard-types | 0.8.3 | MIT OR Apache-2.0 | Pyfisch | <https://github.com/rust-windowing/keyboard-types> |
| lazy_static | 1.5.1 | MIT OR Apache-2.0 | Marvin Löbel | <https://github.com/rust-lang-nursery/lazy-static.rs> |
| libc | 0.2.191 | MIT OR Apache-2.0 | see repository | <https://github.com/rust-lang/libc> |
| litemap | 0.8.3 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | Amanieu d'Antras | <https://github.com/Amanieu/parking_lot> |
| log | 0.4.35 | MIT OR Apache-2.0 | The Rust Project Developers | <https://github.com/rust-lang/log> |
| markup5ever | 0.39.0 | MIT OR Apache-2.0 | The html5ever Project Developers | <https://github.com/servo/html5ever> |
| memchr | 2.8.3 | Unlicense OR MIT | Andrew Gallant, bluss | <https://github.com/BurntSushi/memchr> |
| mime | 0.3.18 | MIT OR Apache-2.0 | Sean McArthur | <https://github.com/hyperium/mime> |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | Frommi, oyvindln, Rich Geldreich richgel99@gmail.com | <https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide> |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | Frommi, oyvindln, Rich Geldreich richgel99@gmail.com | <https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide> |
| mio | 1.2.5 | MIT | Carl Lerche, Thomas de Zeeuw, Tokio Contributors | <https://github.com/tokio-rs/mio> |
| muda | 0.20.0 | Apache-2.0 OR MIT | see repository | <https://github.com/tauri-apps/muda> |
| multiversion_no_op | 1.0.0 | Apache-2.0 OR MIT | Henri Sivonen | <https://github.com/hsivonen/multiversion_no_op> |
| new_debug_unreachable | 1.0.6 | MIT | Matt Brubeck, Jonathan Reem | <https://github.com/mbrubeck/rust-debug-unreachable> |
| num-conv | 0.2.2 | MIT OR Apache-2.0 | Jacob Pratt | <https://github.com/jhpratt/num-conv> |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | The Rust Project Developers | <https://github.com/rust-num/num-traits> |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | Aleksey Kladov | <https://github.com/matklad/once_cell> |
| option-ext | 0.2.0 | MPL-2.0 | Simon Ochsenreither | <https://github.com/soc/option-ext.git> |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | Amanieu d'Antras | <https://github.com/Amanieu/parking_lot> |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | Amanieu d'Antras | <https://github.com/Amanieu/parking_lot> |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | The rust-url developers | <https://github.com/servo/rust-url/> |
| phf | 0.13.1 | MIT | Steven Fackler | <https://github.com/rust-phf/rust-phf> |
| phf_generator | 0.13.1 | MIT | Steven Fackler | <https://github.com/rust-phf/rust-phf> |
| phf_macros | 0.13.1 | MIT | Steven Fackler | <https://github.com/rust-phf/rust-phf> |
| phf_shared | 0.13.1 | MIT | Steven Fackler | <https://github.com/rust-phf/rust-phf> |
| pin-project-lite | 0.2.18 | Apache-2.0 OR MIT | see repository | <https://github.com/taiki-e/pin-project-lite> |
| plist | 1.10.4 | MIT | Ed Barnard | <https://github.com/ebarnard/rust-plist/> |
| png | 0.18.1 | MIT OR Apache-2.0 | The image-rs Developers | <https://github.com/image-rs/image-png> |
| potential_utf | 0.1.6 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| powerfmt | 0.2.1 | MIT OR Apache-2.0 | Jacob Pratt | <https://github.com/jhpratt/powerfmt> |
| precomputed-hash | 0.1.1 | MIT | Emilio Cobos Álvarez | <https://github.com/emilio/precomputed-hash> |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | David Tolnay, Alex Crichton | <https://github.com/dtolnay/proc-macro2> |
| quick-xml | 0.42.0 | MIT | see repository | <https://github.com/tafia/quick-xml> |
| quote | 1.0.47 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/quote> |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | Osspial | <https://github.com/rust-windowing/raw-window-handle> |
| ref-cast | 1.0.27 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/ref-cast> |
| ref-cast-impl | 1.0.27 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/ref-cast> |
| regex | 1.13.2 | MIT OR Apache-2.0 | The Rust Project Developers, Andrew Gallant | <https://github.com/rust-lang/regex> |
| regex-automata | 0.4.19 | MIT OR Apache-2.0 | The Rust Project Developers, Andrew Gallant | <https://github.com/rust-lang/regex> |
| regex-syntax | 0.8.12 | MIT OR Apache-2.0 | The Rust Project Developers, Andrew Gallant | <https://github.com/rust-lang/regex> |
| rustc-hash | 2.1.3 | Apache-2.0 OR MIT | The Rust Project Developers | <https://github.com/rust-lang/rustc-hash> |
| same-file | 1.0.6 | Unlicense/MIT | Andrew Gallant | <https://github.com/BurntSushi/same-file> |
| schemars | 1.2.3 | MIT | Graham Esau | <https://github.com/GREsau/schemars> |
| schemars | 0.8.22 | MIT | Graham Esau | <https://github.com/GREsau/schemars> |
| schemars | 0.9.0 | MIT | Graham Esau | <https://github.com/GREsau/schemars> |
| schemars_derive | 0.8.22 | MIT | Graham Esau | <https://github.com/GREsau/schemars> |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | bluss | <https://github.com/bluss/scopeguard> |
| selectors | 0.38.0 | MPL-2.0 | The Servo Project Developers | <https://github.com/servo/stylo> |
| semver | 1.0.28 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/semver> |
| serde | 1.0.229 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay | <https://github.com/serde-rs/serde> |
| serde-untagged | 0.1.9 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/serde-untagged> |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay | <https://github.com/serde-rs/serde> |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay | <https://github.com/serde-rs/serde> |
| serde_derive_internals | 0.29.1 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay | <https://github.com/serde-rs/serde> |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | see repository | <https://github.com/serde-rs/json> |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/serde-repr> |
| serde_spanned | 1.1.3 | MIT OR Apache-2.0 | see repository | <https://github.com/toml-rs/toml> |
| serde_with | 3.25.0 | MIT OR Apache-2.0 | Jonas Bushart, Marcin Kaźmierczak | <https://github.com/jonasbb/serde_with/> |
| serde_with_macros | 3.25.0 | MIT OR Apache-2.0 | Jonas Bushart | <https://github.com/jonasbb/serde_with/> |
| serialize-to-javascript | 0.1.2 | MIT OR Apache-2.0 | Chip Reed | <https://github.com/chippers/serialize-to-javascript> |
| serialize-to-javascript-impl | 0.1.2 | MIT OR Apache-2.0 | Chip Reed | <https://github.com/chippers/serialize-to-javascript> |
| servo_arc | 0.4.3 | MIT OR Apache-2.0 | The Servo Project Developers | <https://github.com/servo/stylo> |
| sha2 | 0.11.1 | MIT OR Apache-2.0 | RustCrypto Developers | <https://github.com/RustCrypto/hashes> |
| simd-adler32 | 0.3.10 | MIT | Marvin Countryman | <https://github.com/mcountryman/simd-adler32> |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | Hans Kratz | <https://github.com/rusticstuff/simdutf8> |
| siphasher | 1.0.4 | MIT OR Apache-2.0 | Frank Denis | <https://github.com/jedisct1/rust-siphash> |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | The Servo Project Developers | <https://github.com/smallvec/smallvec> |
| socket2 | 0.6.5 | MIT OR Apache-2.0 | Alex Crichton, Thomas de Zeeuw | <https://github.com/rust-lang/socket2> |
| softbuffer | 0.4.8 | MIT OR Apache-2.0 | see repository | <https://github.com/rust-windowing/softbuffer> |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | Robert Grosse | <https://github.com/storyyeller/stable_deref_trait> |
| string_cache | 0.9.0 | MIT OR Apache-2.0 | The Servo Project Developers | <https://github.com/servo/string-cache> |
| strsim | 0.11.1 | MIT | Danny Guo, maxbachmann | <https://github.com/rapidfuzz/strsim-rs> |
| symphonia | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-bundle-flac | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-bundle-mp3 | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-codec-aac | 0.5.5 | MPL-2.0 | Philip Deljanov, Kostya Shishkov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-codec-adpcm | 0.5.5 | MPL-2.0 | Philip Deljanov, Johannes Hackel | <https://github.com/pdeljanov/Symphonia> |
| symphonia-codec-alac | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-codec-pcm | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-codec-vorbis | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-core | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-format-caf | 0.5.5 | MPL-2.0 | Ian Hobson, Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-format-isomp4 | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-format-mkv | 0.5.5 | MPL-2.0 | Dariusz Niedoba | <https://github.com/pdeljanov/Symphonia> |
| symphonia-format-ogg | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-format-riff | 0.5.5 | MPL-2.0 | Philip Deljanov, dedobbin | <https://github.com/pdeljanov/Symphonia> |
| symphonia-metadata | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| symphonia-utils-xiph | 0.5.5 | MPL-2.0 | Philip Deljanov | <https://github.com/pdeljanov/Symphonia> |
| syn | 3.0.10 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/syn> |
| syn | 2.0.119 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/syn> |
| synstructure | 0.14.0 | MIT | Nika Layzell | <https://github.com/mystor/synstructure> |
| tao | 0.37.3 | Apache-2.0 | Tauri Programme within The Commons Conservancy, The winit contributors | <https://github.com/tauri-apps/tao> |
| tauri | 2.12.7 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/tauri> |
| tauri-codegen | 2.7.6 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/tauri> |
| tauri-macros | 2.7.6 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/tauri> |
| tauri-runtime | 2.12.4 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/tauri> |
| tauri-runtime-wry | 2.12.5 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/tauri> |
| tauri-utils | 2.10.4 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/tauri> |
| tendril | 0.5.1 | MIT OR Apache-2.0 | Keegan McAllister, Simon Sapin, Chris Morgan | <https://github.com/servo/html5ever> |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/thiserror> |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/thiserror> |
| time | 0.3.55 | MIT OR Apache-2.0 | Jacob Pratt, Time contributors | <https://github.com/time-rs/time> |
| time-core | 0.1.9 | MIT OR Apache-2.0 | Jacob Pratt, Time contributors | <https://github.com/time-rs/time> |
| time-macros | 0.2.32 | MIT OR Apache-2.0 | Jacob Pratt, Time contributors | <https://github.com/time-rs/time> |
| tinystr | 0.8.5 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | Lokathor | <https://github.com/Lokathor/tinyvec> |
| tokio | 1.54.1 | MIT | Tokio Contributors | <https://github.com/tokio-rs/tokio> |
| toml | 1.2.2+spec-1.1.0 | MIT OR Apache-2.0 | see repository | <https://github.com/toml-rs/toml> |
| toml_datetime | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | see repository | <https://github.com/toml-rs/toml> |
| toml_parser | 1.1.6+spec-1.1.0 | MIT OR Apache-2.0 | see repository | <https://github.com/toml-rs/toml> |
| toml_writer | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | see repository | <https://github.com/toml-rs/toml> |
| tracing | 0.1.44 | MIT | Eliza Weisman, Tokio Contributors | <https://github.com/tokio-rs/tracing> |
| tracing-core | 0.1.36 | MIT | Tokio Contributors | <https://github.com/tokio-rs/tracing> |
| tray-icon | 0.25.1 | MIT OR Apache-2.0 | see repository | <https://github.com/tauri-apps/tray-icon> |
| typeid | 1.0.3 | MIT OR Apache-2.0 | David Tolnay | <https://github.com/dtolnay/typeid> |
| typenum | 1.20.1 | MIT OR Apache-2.0 | see repository | <https://github.com/paholg/typenum> |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | David Tolnay | <https://github.com/dtolnay/unicode-ident> |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 | kwantam, Manish Goregaokar | <https://github.com/unicode-rs/unicode-segmentation> |
| url | 2.5.9 | MIT OR Apache-2.0 | The rust-url developers | <https://github.com/servo/rust-url> |
| urlpattern | 0.6.0 | MIT | the Deno authors, crowlKats | <https://github.com/denoland/rust-urlpattern> |
| utf8_iter | 1.1.0 | Apache-2.0 OR MIT | Henri Sivonen | <https://github.com/hsivonen/utf8_iter> |
| utf_types | 1.0.0 | Apache-2.0 OR MIT | Henri Sivonen | <https://github.com/hsivonen/utf_types> |
| uuid | 1.29.3 | Apache-2.0 OR MIT | see repository | <https://github.com/uuid-rs/uuid> |
| walkdir | 2.5.1 | Unlicense/MIT | Andrew Gallant | <https://github.com/BurntSushi/walkdir> |
| web-time | 1.1.0 | MIT OR Apache-2.0 | see repository | <https://github.com/daxpedda/web-time> |
| web_atoms | 0.2.6 | MIT OR Apache-2.0 | The html5ever Project Developers | <https://github.com/servo/html5ever> |
| webview2-com | 0.39.1 | MIT | see repository | <https://github.com/wravery/webview2-rs> |
| webview2-com-macros | 0.8.1 | MIT | see repository | <https://github.com/wravery/webview2-rs> |
| webview2-com-sys | 0.39.1 | MIT | see repository | <https://github.com/wravery/webview2-rs> |
| winapi-util | 0.1.11 | Unlicense OR MIT | Andrew Gallant | <https://github.com/BurntSushi/winapi-util> |
| window-vibrancy | 0.8.1 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/tauri-plugin-vibrancy> |
| windows | 0.62.2 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-future | 0.3.2 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| windows-version | 0.1.7 | MIT OR Apache-2.0 | see repository | <https://github.com/microsoft/windows-rs> |
| winnow | 1.0.5 | MIT | see repository | <https://github.com/winnow-rs/winnow> |
| writeable | 0.6.4 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| wry | 0.57.3 | Apache-2.0 OR MIT | Tauri Programme within The Commons Conservancy | <https://github.com/tauri-apps/wry> |
| yoke | 0.8.4 | Unicode-3.0 | Manish Goregaokar | <https://github.com/unicode-org/icu4x> |
| yoke-derive | 0.8.4 | Unicode-3.0 | Manish Goregaokar | <https://github.com/unicode-org/icu4x> |
| zerofrom | 0.1.8 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | Manish Goregaokar | <https://github.com/unicode-org/icu4x> |
| zerotrie | 0.2.5 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| zerovec | 0.11.9 | Unicode-3.0 | The ICU4X Project Developers | <https://github.com/unicode-org/icu4x> |
| zerovec-derive | 0.11.7 | Unicode-3.0 | Manish Goregaokar | <https://github.com/unicode-org/icu4x> |
| zlib-rs | 0.6.8 | Zlib | see repository | <https://github.com/trifectatechfoundation/zlib-rs> |
| zmij | 1.0.23 | MIT | David Tolnay | <https://github.com/dtolnay/zmij> |

Source of every crate is available at the URL given and, for exact versions, from <https://crates.io> (`https://crates.io/crates/<name>/<version>`). Versions are pinned in `Cargo.lock`.

### Mozilla Public License 2.0 crates

These crates are licensed MPL-2.0: `symphonia` and its `symphonia-*` codec and format crates (0.5.5, <https://github.com/pdeljanov/Symphonia>), `cssparser`, `cssparser-macros`, `selectors`, `dtoa-short` (<https://github.com/servo>) and `option-ext` (<https://github.com/soc/option-ext>).
They are used **unmodified**. Their source is available from the URLs above and from crates.io at the pinned versions. The MPL-2.0 text is in section 7. MPL-2.0 is a file-level licence: our own files are not affected, and MPL section 3.3 allows combining with GPL-3.0 code.

## 5. Not bundled

- **ViGEmBus** (virtual Xbox 360 controller driver, BSD-3-Clause, <https://github.com/nefarius/ViGEmBus>): not included in the installer. Users install it separately. The Studio contains its own minimal client that talks to the driver with `DeviceIoControl`; no ViGEm code is included.
- **Valve's CAD downloads** (STEP files, drawings): not included in this repository; only the derived files listed in section 1 are.
- **Steam / Steam Input**: not included and not required.

## 6. Compatibility with GPL-3.0

Reviewed for distribution of a GPL-3.0-only combined work: **no incompatible licence found.**

- MIT, BSD-3-Clause, Zlib, Unicode-3.0, 0BSD, Unlicense, CC0-1.0 / MIT-0 and Apache-2.0 (version 2) are compatible with GPL-3.0.
- MPL-2.0 is compatible with GPL-3.0 through its secondary-licence clause (section 3.3); the MPL files stay under MPL-2.0.
- Fonts under the SIL OFL 1.1 and Apache-2.0 are data files bundled alongside the program, not linked code.
- **Not GPL:** the Valve-derived model, legends, skin kit and logo (CC BY-NC-SA 4.0). They are separate data files, not linked code, so the GPL for the program and CC BY-NC-SA for those files can sit in one installer as an aggregate. Do not relicense them under the GPL, do not copy GPL code into them, and do not sell the installer: the "NonCommercial" term would be broken.
- Crates with no licence expression: none among the third-party crates. (The four listed without one in `cargo metadata` are this project's own crates, now declared GPL-3.0-only in their `Cargo.toml`.)

## 7. Licence texts

### MIT License (generic text; the copyright holders are those listed for each component above)

```text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

### three.js (MIT)

```text
The MIT License

Copyright © 2010-2024 three.js authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

### Apache License 2.0 (material-color-utilities, Roboto, Material Symbols and the Apache-2.0 crates)

```text
                              Apache License
                        Version 2.0, January 2004
                     http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

1. Definitions.

   "License" shall mean the terms and conditions for use, reproduction,
   and distribution as defined by Sections 1 through 9 of this document.

   "Licensor" shall mean the copyright owner or entity authorized by
   the copyright owner that is granting the License.

   "Legal Entity" shall mean the union of the acting entity and all
   other entities that control, are controlled by, or are under common
   control with that entity. For the purposes of this definition,
   "control" means (i) the power, direct or indirect, to cause the
   direction or management of such entity, whether by contract or
   otherwise, or (ii) ownership of fifty percent (50%) or more of the
   outstanding shares, or (iii) beneficial ownership of such entity.

   "You" (or "Your") shall mean an individual or Legal Entity
   exercising permissions granted by this License.

   "Source" form shall mean the preferred form for making modifications,
   including but not limited to software source code, documentation
   source, and configuration files.

   "Object" form shall mean any form resulting from mechanical
   transformation or translation of a Source form, including but
   not limited to compiled object code, generated documentation,
   and conversions to other media types.

   "Work" shall mean the work of authorship, whether in Source or
   Object form, made available under the License, as indicated by a
   copyright notice that is included in or attached to the work
   (an example is provided in the Appendix below).

   "Derivative Works" shall mean any work, whether in Source or Object
   form, that is based on (or derived from) the Work and for which the
   editorial revisions, annotations, elaborations, or other modifications
   represent, as a whole, an original work of authorship. For the purposes
   of this License, Derivative Works shall not include works that remain
   separable from, or merely link (or bind by name) to the interfaces of,
   the Work and Derivative Works thereof.

   "Contribution" shall mean any work of authorship, including
   the original version of the Work and any modifications or additions
   to that Work or Derivative Works thereof, that is intentionally
   submitted to Licensor for inclusion in the Work by the copyright owner
   or by an individual or Legal Entity authorized to submit on behalf of
   the copyright owner. For the purposes of this definition, "submitted"
   means any form of electronic, verbal, or written communication sent
   to the Licensor or its representatives, including but not limited to
   communication on electronic mailing lists, source code control systems,
   and issue tracking systems that are managed by, or on behalf of, the
   Licensor for the purpose of discussing and improving the Work, but
   excluding communication that is conspicuously marked or otherwise
   designated in writing by the copyright owner as "Not a Contribution."

   "Contributor" shall mean Licensor and any individual or Legal Entity
   on behalf of whom a Contribution has been received by Licensor and
   subsequently incorporated within the Work.

2. Grant of Copyright License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   copyright license to reproduce, prepare Derivative Works of,
   publicly display, publicly perform, sublicense, and distribute the
   Work and such Derivative Works in Source or Object form.

3. Grant of Patent License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   (except as stated in this section) patent license to make, have made,
   use, offer to sell, sell, import, and otherwise transfer the Work,
   where such license applies only to those patent claims licensable
   by such Contributor that are necessarily infringed by their
   Contribution(s) alone or by combination of their Contribution(s)
   with the Work to which such Contribution(s) was submitted. If You
   institute patent litigation against any entity (including a
   cross-claim or counterclaim in a lawsuit) alleging that the Work
   or a Contribution incorporated within the Work constitutes direct
   or contributory patent infringement, then any patent licenses
   granted to You under this License for that Work shall terminate
   as of the date such litigation is filed.

4. Redistribution. You may reproduce and distribute copies of the
   Work or Derivative Works thereof in any medium, with or without
   modifications, and in Source or Object form, provided that You
   meet the following conditions:

   (a) You must give any other recipients of the Work or
       Derivative Works a copy of this License; and

   (b) You must cause any modified files to carry prominent notices
       stating that You changed the files; and

   (c) You must retain, in the Source form of any Derivative Works
       that You distribute, all copyright, patent, trademark, and
       attribution notices from the Source form of the Work,
       excluding those notices that do not pertain to any part of
       the Derivative Works; and

   (d) If the Work includes a "NOTICE" text file as part of its
       distribution, then any Derivative Works that You distribute must
       include a readable copy of the attribution notices contained
       within such NOTICE file, excluding those notices that do not
       pertain to any part of the Derivative Works, in at least one
       of the following places: within a NOTICE text file distributed
       as part of the Derivative Works; within the Source form or
       documentation, if provided along with the Derivative Works; or,
       within a display generated by the Derivative Works, if and
       wherever such third-party notices normally appear. The contents
       of the NOTICE file are for informational purposes only and
       do not modify the License. You may add Your own attribution
       notices within Derivative Works that You distribute, alongside
       or as an addendum to the NOTICE text from the Work, provided
       that such additional attribution notices cannot be construed
       as modifying the License.

   You may add Your own copyright statement to Your modifications and
   may provide additional or different license terms and conditions
   for use, reproduction, or distribution of Your modifications, or
   for any such Derivative Works as a whole, provided Your use,
   reproduction, and distribution of the Work otherwise complies with
   the conditions stated in this License.

5. Submission of Contributions. Unless You explicitly state otherwise,
   any Contribution intentionally submitted for inclusion in the Work
   by You to the Licensor shall be under the terms and conditions of
   this License, without any additional terms or conditions.
   Notwithstanding the above, nothing herein shall supersede or modify
   the terms of any separate license agreement you may have executed
   with Licensor regarding such Contributions.

6. Trademarks. This License does not grant permission to use the trade
   names, trademarks, service marks, or product names of the Licensor,
   except as required for reasonable and customary use in describing the
   origin of the Work and reproducing the content of the NOTICE file.

7. Disclaimer of Warranty. Unless required by applicable law or
   agreed to in writing, Licensor provides the Work (and each
   Contributor provides its Contributions) on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
   implied, including, without limitation, any warranties or conditions
   of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
   PARTICULAR PURPOSE. You are solely responsible for determining the
   appropriateness of using or redistributing the Work and assume any
   risks associated with Your exercise of permissions under this License.

8. Limitation of Liability. In no event and under no legal theory,
   whether in tort (including negligence), contract, or otherwise,
   unless required by applicable law (such as deliberate and grossly
   negligent acts) or agreed to in writing, shall any Contributor be
   liable to You for damages, including any direct, indirect, special,
   incidental, or consequential damages of any character arising as a
   result of this License or out of the use or inability to use the
   Work (including but not limited to damages for loss of goodwill,
   work stoppage, computer failure or malfunction, or any and all
   other commercial damages or losses), even if such Contributor
   has been advised of the possibility of such damages.

9. Accepting Warranty or Additional Liability. While redistributing
   the Work or Derivative Works thereof, You may choose to offer,
   and charge a fee for, acceptance of support, warranty, indemnity,
   or other liability obligations and/or rights consistent with this
   License. However, in accepting such obligations, You may act only
   on Your own behalf and on Your sole responsibility, not on behalf
   of any other Contributor, and only if You agree to indemnify,
   defend, and hold each Contributor harmless for any liability
   incurred by, or claims asserted against, such Contributor by reason
   of your accepting any such warranty or additional liability.

END OF TERMS AND CONDITIONS
```

### BSD 3-Clause (alloc-no-stdlib, alloc-stdlib, brotli, brotli-decompressor; Dropbox)

```text
Copyright (c) 2016 Dropbox, Inc.
All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### BSD 3-Clause (data in encoding_rs; WHATWG)

```text
Copyright © WHATWG (Apple, Google, Mozilla, Microsoft).

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### Zlib (foldhash, zlib-rs)

```text
Copyright (c) 2024 Orson Peters

This software is provided 'as-is', without any express or implied warranty. In
no event will the authors be held liable for any damages arising from the use of
this software.

Permission is granted to anyone to use this software for any purpose, including
commercial applications, and to alter it and redistribute it freely, subject to
the following restrictions:

1. The origin of this software must not be misrepresented; you must not claim
    that you wrote the original software. If you use this software in a product,
    an acknowledgment in the product documentation would be appreciated but is
    not required.

2. Altered source versions must be plainly marked as such, and must not be
    misrepresented as being the original software.

3. This notice may not be removed or altered from any source distribution.
```

### Unicode License v3 (icu_*, tinystr, zerovec and related ICU4X crates, unicode-ident)

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2020-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0

—

Portions of ICU4X may have been adapted from ICU4C and/or ICU4J.
ICU 1.8.1 to ICU 57.1 © 1995-2016 International Business Machines Corporation and others.
```

### Mozilla Public License 2.0 (symphonia, cssparser, selectors, dtoa-short, option-ext)

```text
Mozilla Public License Version 2.0
==================================

1. Definitions
--------------

1.1. "Contributor"
    means each individual or legal entity that creates, contributes to
    the creation of, or owns Covered Software.

1.2. "Contributor Version"
    means the combination of the Contributions of others (if any) used
    by a Contributor and that particular Contributor's Contribution.

1.3. "Contribution"
    means Covered Software of a particular Contributor.

1.4. "Covered Software"
    means Source Code Form to which the initial Contributor has attached
    the notice in Exhibit A, the Executable Form of such Source Code
    Form, and Modifications of such Source Code Form, in each case
    including portions thereof.

1.5. "Incompatible With Secondary Licenses"
    means

    (a) that the initial Contributor has attached the notice described
        in Exhibit B to the Covered Software; or

    (b) that the Covered Software was made available under the terms of
        version 1.1 or earlier of the License, but not also under the
        terms of a Secondary License.

1.6. "Executable Form"
    means any form of the work other than Source Code Form.

1.7. "Larger Work"
    means a work that combines Covered Software with other material, in 
    a separate file or files, that is not Covered Software.

1.8. "License"
    means this document.

1.9. "Licensable"
    means having the right to grant, to the maximum extent possible,
    whether at the time of the initial grant or subsequently, any and
    all of the rights conveyed by this License.

1.10. "Modifications"
    means any of the following:

    (a) any file in Source Code Form that results from an addition to,
        deletion from, or modification of the contents of Covered
        Software; or

    (b) any new file in Source Code Form that contains any Covered
        Software.

1.11. "Patent Claims" of a Contributor
    means any patent claim(s), including without limitation, method,
    process, and apparatus claims, in any patent Licensable by such
    Contributor that would be infringed, but for the grant of the
    License, by the making, using, selling, offering for sale, having
    made, import, or transfer of either its Contributions or its
    Contributor Version.

1.12. "Secondary License"
    means either the GNU General Public License, Version 2.0, the GNU
    Lesser General Public License, Version 2.1, the GNU Affero General
    Public License, Version 3.0, or any later versions of those
    licenses.

1.13. "Source Code Form"
    means the form of the work preferred for making modifications.

1.14. "You" (or "Your")
    means an individual or a legal entity exercising rights under this
    License. For legal entities, "You" includes any entity that
    controls, is controlled by, or is under common control with You. For
    purposes of this definition, "control" means (a) the power, direct
    or indirect, to cause the direction or management of such entity,
    whether by contract or otherwise, or (b) ownership of more than
    fifty percent (50%) of the outstanding shares or beneficial
    ownership of such entity.

2. License Grants and Conditions
--------------------------------

2.1. Grants

Each Contributor hereby grants You a world-wide, royalty-free,
non-exclusive license:

(a) under intellectual property rights (other than patent or trademark)
    Licensable by such Contributor to use, reproduce, make available,
    modify, display, perform, distribute, and otherwise exploit its
    Contributions, either on an unmodified basis, with Modifications, or
    as part of a Larger Work; and

(b) under Patent Claims of such Contributor to make, use, sell, offer
    for sale, have made, import, and otherwise transfer either its
    Contributions or its Contributor Version.

2.2. Effective Date

The licenses granted in Section 2.1 with respect to any Contribution
become effective for each Contribution on the date the Contributor first
distributes such Contribution.

2.3. Limitations on Grant Scope

The licenses granted in this Section 2 are the only rights granted under
this License. No additional rights or licenses will be implied from the
distribution or licensing of Covered Software under this License.
Notwithstanding Section 2.1(b) above, no patent license is granted by a
Contributor:

(a) for any code that a Contributor has removed from Covered Software;
    or

(b) for infringements caused by: (i) Your and any other third party's
    modifications of Covered Software, or (ii) the combination of its
    Contributions with other software (except as part of its Contributor
    Version); or

(c) under Patent Claims infringed by Covered Software in the absence of
    its Contributions.

This License does not grant any rights in the trademarks, service marks,
or logos of any Contributor (except as may be necessary to comply with
the notice requirements in Section 3.4).

2.4. Subsequent Licenses

No Contributor makes additional grants as a result of Your choice to
distribute the Covered Software under a subsequent version of this
License (see Section 10.2) or under the terms of a Secondary License (if
permitted under the terms of Section 3.3).

2.5. Representation

Each Contributor represents that the Contributor believes its
Contributions are its original creation(s) or it has sufficient rights
to grant the rights to its Contributions conveyed by this License.

2.6. Fair Use

This License is not intended to limit any rights You have under
applicable copyright doctrines of fair use, fair dealing, or other
equivalents.

2.7. Conditions

Sections 3.1, 3.2, 3.3, and 3.4 are conditions of the licenses granted
in Section 2.1.

3. Responsibilities
-------------------

3.1. Distribution of Source Form

All distribution of Covered Software in Source Code Form, including any
Modifications that You create or to which You contribute, must be under
the terms of this License. You must inform recipients that the Source
Code Form of the Covered Software is governed by the terms of this
License, and how they can obtain a copy of this License. You may not
attempt to alter or restrict the recipients' rights in the Source Code
Form.

3.2. Distribution of Executable Form

If You distribute Covered Software in Executable Form then:

(a) such Covered Software must also be made available in Source Code
    Form, as described in Section 3.1, and You must inform recipients of
    the Executable Form how they can obtain a copy of such Source Code
    Form by reasonable means in a timely manner, at a charge no more
    than the cost of distribution to the recipient; and

(b) You may distribute such Executable Form under the terms of this
    License, or sublicense it under different terms, provided that the
    license for the Executable Form does not attempt to limit or alter
    the recipients' rights in the Source Code Form under this License.

3.3. Distribution of a Larger Work

You may create and distribute a Larger Work under terms of Your choice,
provided that You also comply with the requirements of this License for
the Covered Software. If the Larger Work is a combination of Covered
Software with a work governed by one or more Secondary Licenses, and the
Covered Software is not Incompatible With Secondary Licenses, this
License permits You to additionally distribute such Covered Software
under the terms of such Secondary License(s), so that the recipient of
the Larger Work may, at their option, further distribute the Covered
Software under the terms of either this License or such Secondary
License(s).

3.4. Notices

You may not remove or alter the substance of any license notices
(including copyright notices, patent notices, disclaimers of warranty,
or limitations of liability) contained within the Source Code Form of
the Covered Software, except that You may alter any license notices to
the extent required to remedy known factual inaccuracies.

3.5. Application of Additional Terms

You may choose to offer, and to charge a fee for, warranty, support,
indemnity or liability obligations to one or more recipients of Covered
Software. However, You may do so only on Your own behalf, and not on
behalf of any Contributor. You must make it absolutely clear that any
such warranty, support, indemnity, or liability obligation is offered by
You alone, and You hereby agree to indemnify every Contributor for any
liability incurred by such Contributor as a result of warranty, support,
indemnity or liability terms You offer. You may include additional
disclaimers of warranty and limitations of liability specific to any
jurisdiction.

4. Inability to Comply Due to Statute or Regulation
---------------------------------------------------

If it is impossible for You to comply with any of the terms of this
License with respect to some or all of the Covered Software due to
statute, judicial order, or regulation then You must: (a) comply with
the terms of this License to the maximum extent possible; and (b)
describe the limitations and the code they affect. Such description must
be placed in a text file included with all distributions of the Covered
Software under this License. Except to the extent prohibited by statute
or regulation, such description must be sufficiently detailed for a
recipient of ordinary skill to be able to understand it.

5. Termination
--------------

5.1. The rights granted under this License will terminate automatically
if You fail to comply with any of its terms. However, if You become
compliant, then the rights granted under this License from a particular
Contributor are reinstated (a) provisionally, unless and until such
Contributor explicitly and finally terminates Your grants, and (b) on an
ongoing basis, if such Contributor fails to notify You of the
non-compliance by some reasonable means prior to 60 days after You have
come back into compliance. Moreover, Your grants from a particular
Contributor are reinstated on an ongoing basis if such Contributor
notifies You of the non-compliance by some reasonable means, this is the
first time You have received notice of non-compliance with this License
from such Contributor, and You become compliant prior to 30 days after
Your receipt of the notice.

5.2. If You initiate litigation against any entity by asserting a patent
infringement claim (excluding declaratory judgment actions,
counter-claims, and cross-claims) alleging that a Contributor Version
directly or indirectly infringes any patent, then the rights granted to
You by any and all Contributors for the Covered Software under Section
2.1 of this License shall terminate.

5.3. In the event of termination under Sections 5.1 or 5.2 above, all
end user license agreements (excluding distributors and resellers) which
have been validly granted by You or Your distributors under this License
prior to termination shall survive termination.

************************************************************************
*                                                                      *
*  6. Disclaimer of Warranty                                           *
*  -------------------------                                           *
*                                                                      *
*  Covered Software is provided under this License on an "as is"       *
*  basis, without warranty of any kind, either expressed, implied, or  *
*  statutory, including, without limitation, warranties that the       *
*  Covered Software is free of defects, merchantable, fit for a        *
*  particular purpose or non-infringing. The entire risk as to the     *
*  quality and performance of the Covered Software is with You.        *
*  Should any Covered Software prove defective in any respect, You     *
*  (not any Contributor) assume the cost of any necessary servicing,   *
*  repair, or correction. This disclaimer of warranty constitutes an   *
*  essential part of this License. No use of any Covered Software is   *
*  authorized under this License except under this disclaimer.         *
*                                                                      *
************************************************************************

************************************************************************
*                                                                      *
*  7. Limitation of Liability                                          *
*  --------------------------                                          *
*                                                                      *
*  Under no circumstances and under no legal theory, whether tort      *
*  (including negligence), contract, or otherwise, shall any           *
*  Contributor, or anyone who distributes Covered Software as          *
*  permitted above, be liable to You for any direct, indirect,         *
*  special, incidental, or consequential damages of any character      *
*  including, without limitation, damages for lost profits, loss of    *
*  goodwill, work stoppage, computer failure or malfunction, or any    *
*  and all other commercial damages or losses, even if such party      *
*  shall have been informed of the possibility of such damages. This   *
*  limitation of liability shall not apply to liability for death or   *
*  personal injury resulting from such party's negligence to the       *
*  extent applicable law prohibits such limitation. Some               *
*  jurisdictions do not allow the exclusion or limitation of           *
*  incidental or consequential damages, so this exclusion and          *
*  limitation may not apply to You.                                    *
*                                                                      *
************************************************************************

8. Litigation
-------------

Any litigation relating to this License may be brought only in the
courts of a jurisdiction where the defendant maintains its principal
place of business and such litigation shall be governed by laws of that
jurisdiction, without reference to its conflict-of-law provisions.
Nothing in this Section shall prevent a party's ability to bring
cross-claims or counter-claims.

9. Miscellaneous
----------------

This License represents the complete agreement concerning the subject
matter hereof. If any provision of this License is held to be
unenforceable, such provision shall be reformed only to the extent
necessary to make it enforceable. Any law or regulation which provides
that the language of a contract shall be construed against the drafter
shall not be used to construe this License against a Contributor.

10. Versions of the License
---------------------------

10.1. New Versions

Mozilla Foundation is the license steward. Except as provided in Section
10.3, no one other than the license steward has the right to modify or
publish new versions of this License. Each version will be given a
distinguishing version number.

10.2. Effect of New Versions

You may distribute the Covered Software under the terms of the version
of the License under which You originally received the Covered Software,
or under the terms of any subsequent version published by the license
steward.

10.3. Modified Versions

If you create software not governed by this License, and you want to
create a new license for such software, you may create and use a
modified version of this License if you rename the license and remove
any references to the name of the license steward (except to note that
such modified license differs from this License).

10.4. Distributing Source Code Form that is Incompatible With Secondary
Licenses

If You choose to distribute Source Code Form that is Incompatible With
Secondary Licenses under the terms of this version of the License, the
notice described in Exhibit B of this License must be attached.

Exhibit A - Source Code Form License Notice
-------------------------------------------

  This Source Code Form is subject to the terms of the Mozilla Public
  License, v. 2.0. If a copy of the MPL was not distributed with this
  file, You can obtain one at https://mozilla.org/MPL/2.0/.

If it is not possible or desirable to put the notice in a particular
file, then You may include the notice in a location (such as a LICENSE
file in a relevant directory) where a recipient would be likely to look
for such a notice.

You may add additional accurate notices of copyright ownership.

Exhibit B - "Incompatible With Secondary Licenses" Notice
---------------------------------------------------------

  This Source Code Form is "Incompatible With Secondary Licenses", as
  defined by the Mozilla Public License, v. 2.0.
```

### SIL Open Font License 1.1 (Roboto Flex)

```text
Copyright 2017 The Roboto Flex Project Authors (https://github.com/googlefonts/roboto-flex)

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL


-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

### Valve's notice and CC BY-NC-SA 4.0 (3D model, legends, skin kit)

```text
# License 

Valve Corporation (“Valve”) has released the digital plans and drawings distributed with this document (the “Materials”) under the Creative Commons Attribution-NonCommercial-Sharealike 4.0 International license (http://creativecommons.org/licenses/by-nc-sa/4.0/). You are free to use and modify the Materials in accordance with this license e.g. for printing or 3D printing your own skins, accessories or other modifications, provide you give proper attribution to Valve, do not claim or imply association with or endorsement by Valve and do not use it for commercial purposes. 

If you are interested in creating a commercial product based on the Materials, please get in touch with Valve. 

Furthermore, please be aware that opening the outside enclosure of your Steam hardware will void a warranty you may otherwise enjoy (https://support.steampowered.com/kb_article.php?ref=4577-TUJV-6223). 


Copyright 2026 Valve Corporation




## Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International Public License
By exercising the Licensed Rights (defined below), You accept and agree to be bound by the terms and conditions of this Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International Public License ("Public License"). To the extent this Public License may be interpreted as a contract, You are granted the Licensed Rights in consideration of Your acceptance of these terms and conditions, and the Licensor grants You such rights in consideration of benefits the Licensor receives from making the Licensed Material available under these terms and conditions.

# Section 1 – Definitions.
a.	Adapted Material means material subject to Copyright and Similar Rights that is derived from or based upon the Licensed Material and in which the Licensed Material is translated, altered, arranged, transformed, or otherwise modified in a manner requiring permission under the Copyright and Similar Rights held by the Licensor. For purposes of this Public License, where the Licensed Material is a musical work, performance, or sound recording, Adapted Material is always produced where the Licensed Material is synched in timed relation with a moving image.
b.	Adapter's License means the license You apply to Your Copyright and Similar Rights in Your contributions to Adapted Material in accordance with the terms and conditions of this Public License.
c.	BY-NC-SA Compatible License means a license listed at creativecommons.org/compatiblelicenses, approved by Creative Commons as essentially the equivalent of this Public License.
d.	Copyright and Similar Rights means copyright and/or similar rights closely related to copyright including, without limitation, performance, broadcast, sound recording, and Sui Generis Database Rights, without regard to how the rights are labeled or categorized. For purposes of this Public License, the rights specified in Section 2(b)(1)-(2) are not Copyright and Similar Rights.
e.	Effective Technological Measures means those measures that, in the absence of proper authority, may not be circumvented under laws fulfilling obligations under Article 11 of the WIPO Copyright Treaty adopted on December 20, 1996, and/or similar international agreements.
f.	Exceptions and Limitations means fair use, fair dealing, and/or any other exception or limitation to Copyright and Similar Rights that applies to Your use of the Licensed Material.
g.	License Elements means the license attributes listed in the name of a Creative Commons Public License. The License Elements of this Public License are Attribution, NonCommercial, and ShareAlike.
h.	Licensed Material means the artistic or literary work, database, or other material to which the Licensor applied this Public License.
i.	Licensed Rights means the rights granted to You subject to the terms and conditions of this Public License, which are limited to all Copyright and Similar Rights that apply to Your use of the Licensed Material and that the Licensor has authority to license.
j.	Licensor means the individual(s) or entity(ies) granting rights under this Public License.
k.	NonCommercial means not primarily intended for or directed towards commercial advantage or monetary compensation. For purposes of this Public License, the exchange of the Licensed Material for other material subject to Copyright and Similar Rights by digital file-sharing or similar means is NonCommercial provided there is no payment of monetary compensation in connection with the exchange.
l.	Share means to provide material to the public by any means or process that requires permission under the Licensed Rights, such as reproduction, public display, public performance, distribution, dissemination, communication, or importation, and to make material available to the public including in ways that members of the public may access the material from a place and at a time individually chosen by them.
m.	Sui Generis Database Rights means rights other than copyright resulting from Directive 96/9/EC of the European Parliament and of the Council of 11 March 1996 on the legal protection of databases, as amended and/or succeeded, as well as other essentially equivalent rights anywhere in the world.
n.	You means the individual or entity exercising the Licensed Rights under this Public License. Your has a corresponding meaning.

# Section 2 – Scope.
a.	License grant. 
1.	Subject to the terms and conditions of this Public License, the Licensor hereby grants You a worldwide, royalty-free, non-sublicensable, non-exclusive, irrevocable license to exercise the Licensed Rights in the Licensed Material to: 
A.	reproduce and Share the Licensed Material, in whole or in part, for NonCommercial purposes only; and
B.	produce, reproduce, and Share Adapted Material for NonCommercial purposes only.
2.	Exceptions and Limitations. For the avoidance of doubt, where Exceptions and Limitations apply to Your use, this Public License does not apply, and You do not need to comply with its terms and conditions.
3.	Term. The term of this Public License is specified in Section 6(a).
4.	Media and formats; technical modifications allowed. The Licensor authorizes You to exercise the Licensed Rights in all media and formats whether now known or hereafter created, and to make technical modifications necessary to do so. The Licensor waives and/or agrees not to assert any right or authority to forbid You from making technical modifications necessary to exercise the Licensed Rights, including technical modifications necessary to circumvent Effective Technological Measures. For purposes of this Public License, simply making modifications authorized by this Section 2(a)(4) never produces Adapted Material.
5.	Downstream recipients. 
A.	Offer from the Licensor – Licensed Material. Every recipient of the Licensed Material automatically receives an offer from the Licensor to exercise the Licensed Rights under the terms and conditions of this Public License.
B.	Additional offer from the Licensor – Adapted Material. Every recipient of Adapted Material from You automatically receives an offer from the Licensor to exercise the Licensed Rights in the Adapted Material under the conditions of the Adapter’s License You apply.
C.	No downstream restrictions. You may not offer or impose any additional or different terms or conditions on, or apply any Effective Technological Measures to, the Licensed Material if doing so restricts exercise of the Licensed Rights by any recipient of the Licensed Material.
6.	No endorsement. Nothing in this Public License constitutes or may be construed as permission to assert or imply that You are, or that Your use of the Licensed Material is, connected with, or sponsored, endorsed, or granted official status by, the Licensor or others designated to receive attribution as provided in Section 3(a)(1)(A)(i).
b.	Other rights.
1.	Moral rights, such as the right of integrity, are not licensed under this Public License, nor are publicity, privacy, and/or other similar personality rights; however, to the extent possible, the Licensor waives and/or agrees not to assert any such rights held by the Licensor to the limited extent necessary to allow You to exercise the Licensed Rights, but not otherwise.
2.	Patent and trademark rights are not licensed under this Public License.
3.	To the extent possible, the Licensor waives any right to collect royalties from You for the exercise of the Licensed Rights, whether directly or through a collecting society under any voluntary or waivable statutory or compulsory licensing scheme. In all other cases the Licensor expressly reserves any right to collect such royalties, including when the Licensed Material is used other than for NonCommercial purposes.

# Section 3 – License Conditions.
Your exercise of the Licensed Rights is expressly made subject to the following conditions.
a.	Attribution.
1.	If You Share the Licensed Material (including in modified form), You must:
A.	retain the following if it is supplied by the Licensor with the Licensed Material: 
i.	identification of the creator(s) of the Licensed Material and any others designated to receive attribution, in any reasonable manner requested by the Licensor (including by pseudonym if designated);
ii.	a copyright notice;
iii.	a notice that refers to this Public License; 
iv.	a notice that refers to the disclaimer of warranties;
v.	a URI or hyperlink to the Licensed Material to the extent reasonably practicable;
B.	indicate if You modified the Licensed Material and retain an indication of any previous modifications; and
C.	indicate the Licensed Material is licensed under this Public License, and include the text of, or the URI or hyperlink to, this Public License.
2.	You may satisfy the conditions in Section 3(a)(1) in any reasonable manner based on the medium, means, and context in which You Share the Licensed Material. For example, it may be reasonable to satisfy the conditions by providing a URI or hyperlink to a resource that includes the required information.
3.	If requested by the Licensor, You must remove any of the information required by Section 3(a)(1)(A) to the extent reasonably practicable.
b.	ShareAlike. 
In addition to the conditions in Section 3(a), if You Share Adapted Material You produce, the following conditions also apply.
1.	The Adapter’s License You apply must be a Creative Commons license with the same License Elements, this version or later, or a BY-NC-SA Compatible License.
2.	You must include the text of, or the URI or hyperlink to, the Adapter's License You apply. You may satisfy this condition in any reasonable manner based on the medium, means, and context in which You Share Adapted Material.
3.	You may not offer or impose any additional or different terms or conditions on, or apply any Effective Technological Measures to, Adapted Material that restrict exercise of the rights granted under the Adapter's License You apply.

# Section 4 – Sui Generis Database Rights.
Where the Licensed Rights include Sui Generis Database Rights that apply to Your use of the Licensed Material:
a.	for the avoidance of doubt, Section 2(a)(1) grants You the right to extract, reuse, reproduce, and Share all or a substantial portion of the contents of the database for NonCommercial purposes only;
b.	if You include all or a substantial portion of the database contents in a database in which You have Sui Generis Database Rights, then the database in which You have Sui Generis Database Rights (but not its individual contents) is Adapted Material, including for purposes of Section 3(b); and
c.	You must comply with the conditions in Section 3(a) if You Share all or a substantial portion of the contents of the database.
For the avoidance of doubt, this Section 4 supplements and does not replace Your obligations under this Public License where the Licensed Rights include other Copyright and Similar Rights. 

# Section 5 – Disclaimer of Warranties and Limitation of Liability.
a.	Unless otherwise separately undertaken by the Licensor, to the extent possible, the Licensor offers the Licensed Material as-is and as-available, and makes no representations or warranties of any kind concerning the Licensed Material, whether express, implied, statutory, or other. This includes, without limitation, warranties of title, merchantability, fitness for a particular purpose, non-infringement, absence of latent or other defects, accuracy, or the presence or absence of errors, whether or not known or discoverable. Where disclaimers of warranties are not allowed in full or in part, this disclaimer may not apply to You.
b.	To the extent possible, in no event will the Licensor be liable to You on any legal theory (including, without limitation, negligence) or otherwise for any direct, special, indirect, incidental, consequential, punitive, exemplary, or other losses, costs, expenses, or damages arising out of this Public License or use of the Licensed Material, even if the Licensor has been advised of the possibility of such losses, costs, expenses, or damages. Where a limitation of liability is not allowed in full or in part, this limitation may not apply to You.
c.	The disclaimer of warranties and limitation of liability provided above shall be interpreted in a manner that, to the extent possible, most closely approximates an absolute disclaimer and waiver of all liability.

# Section 6 – Term and Termination.
a.	This Public License applies for the term of the Copyright and Similar Rights licensed here. However, if You fail to comply with this Public License, then Your rights under this Public License terminate automatically.
b.	Where Your right to use the Licensed Material has terminated under Section 6(a), it reinstates:
1.	automatically as of the date the violation is cured, provided it is cured within 30 days of Your discovery of the violation; or
2.	upon express reinstatement by the Licensor.
For the avoidance of doubt, this Section 6(b) does not affect any right the Licensor may have to seek remedies for Your violations of this Public License.
c.	For the avoidance of doubt, the Licensor may also offer the Licensed Material under separate terms or conditions or stop distributing the Licensed Material at any time; however, doing so will not terminate this Public License.
d.	Sections 1, 5, 6, 7, and 8 survive termination of this Public License.

# Section 7 – Other Terms and Conditions.
a.	The Licensor shall not be bound by any additional or different terms or conditions communicated by You unless expressly agreed.
b.	Any arrangements, understandings, or agreements regarding the Licensed Material not stated herein are separate from and independent of the terms and conditions of this Public License.
Section 8 – Interpretation.
a.	For the avoidance of doubt, this Public License does not, and shall not be interpreted to, reduce, limit, restrict, or impose conditions on any use of the Licensed Material that could lawfully be made without permission under this Public License.
b.	To the extent possible, if any provision of this Public License is deemed unenforceable, it shall be automatically reformed to the minimum extent necessary to make it enforceable. If the provision cannot be reformed, it shall be severed from this Public License without affecting the enforceability of the remaining terms and conditions.
c.	No term or condition of this Public License will be waived and no failure to comply consented to unless expressly agreed to by the Licensor.
d.	Nothing in this Public License constitutes or may be interpreted as a limitation upon, or waiver of, any privileges and immunities that apply to the Licensor or You, including from the legal processes of any jurisdiction or authority.
```

