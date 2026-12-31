# Pryce artwork credits

[Artwork brief](ART.md) · [Design](DESIGN.md) · [Roadmap](ROADMAP.md)

## Assets

| Asset | Creator and source | Use and changes | Terms and attribution |
| --- | --- | --- | --- |
| [Primary icon](../assets/icon.svg) | Original vector SVG following the [Pory Atlas emblem series](https://github.com/poryatlas/poryatlas/blob/main/docs/ARTWORK.md) | Standard variant (`viewBox="0 0 256 256"`), depicting a frost-indigo & vermilion color-swapped Swinub beside a striding miniature ice figurine; displayed at `72 × 72` in READMEs and sized for `52 × 52` Pory Atlas profile listing | Unofficial personal fan artwork inspired in spirit by *Pokémon Adventures* (Pryce & Swinub) using stylized silhouettes and woodblock palette swaps; third-party motifs remain outside the code license |
| [Emblem variants](../assets/icons/standard/pryce.svg) (`detail`, `standard`, `micro`) | Original vector SVGs | Three scale-tuned variants: [detail](../assets/icons/detail/pryce.svg) (`80–112+ px`), [standard](../assets/icons/standard/pryce.svg) (`48–79 px`), [micro](../assets/icons/micro/pryce.svg) (`16–32 px`) | Same as primary icon |
| [Banner](../assets/banners/pryce.png) & [unlettered plate](../assets/banners/pryce-plate.png) | Generated unlettered 3:1 woodblock plate composited with original vector [wordmark & seal](../assets/banners/pryce-wordmark.svg) | Exact `2172 × 724` (3:1) PNG panorama showing a Prussian-indigo woodblock silhouette of the wheelchair-bound winter sculptor animating three translucent glacier-ice sculptures — taller older sister Blue and shorter younger brother Silver chasing a hopping ice Delibird — beside a frost-indigo Swinub; left quiet sky holds outlined `#FFF1D5` `Pryce` lettering and `64 × 64` `#C34430` [seal](../assets/banners/pryce-seal.svg) | Unofficial personal fan artwork; stylized silhouette and color-swapped woodblock interpretation without copying official art or implying endorsement |

The artwork echoes *Pokémon Adventures* and Pryce's quiet craft: the sculptor animates three translucent glacier-ice sculptures (older sister Blue and younger brother Silver chasing a mischievous ice Delibird across the snowy terrace, subtly echoing the three managed open-source agents `pi`, `omp`, and `dsh`), while the frost-indigo Swinub and miniature ice figurine anchor the circular emblem series.

## Production notes

- **Editable sources** — All emblem variants (`assets/icons/{detail,standard,micro}/pryce.svg`), the primary icon (`assets/icon.svg`), the vermilion seal (`assets/banners/pryce-seal.svg`), the outlined wordmark (`assets/banners/pryce-wordmark.svg`), and the unlettered `2172 × 724` plate (`assets/banners/pryce-plate.png`) are preserved in the repository.
- **Generation** — The unlettered 3:1 shin-hanga woodblock plate (`1728 × 576`) was generated via the built-in image generation tool (Nano Banana), referencing the Pory Atlas woodblock print series for palette, ink outlines, paper grain, and 3:1 negative space, using silhouette abstraction and color-swapping.
- **Manual edits** — All SVG emblems, the vermilion ice-figurine hanko seal, and the outlined geometric sans-serif `Pryce` wordmark paths were authored directly as self-contained SVGs (zero external font dependencies). The unlettered plate was resampled to `2172 × 724` PNG (`assets/banners/pryce-plate.png`) and composited with `assets/banners/pryce-wordmark.svg` to export `assets/banners/pryce.png`.
- **Prompt record** — Documented in [docs/ART.md](ART.md#banner-plate-prompt-record).

## Reuse

The [MIT License](../LICENSE) covers Pryce code and documentation. These icons and banners are personal fan artwork inspired by *Pokémon* / *Pokémon Adventures* (Pryce, Silver, Blue, Swinub and Delibird). The code license grants no rights to third-party characters or motifs. Attribution does not imply endorsement. Review artwork distribution terms separately before including these assets in a release.
