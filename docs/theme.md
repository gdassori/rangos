# Theme and UI scale (T08.6)

The palette in `cli/data/theme.palette` is the canonical colour table. It is compiled into
`rang` and is installed unchanged at `/usr/share/<product id>/theme/palette` on the live
medium and installed disk. The CLI reads that file, falling back to the embedded copy when
it is absent (for example, in a development checkout). The theme names are
`os-dark`, `os-light` and `high-contrast`.

## The launcher in both themes

<div class="rang-shot-grid">
  <figure class="rang-shot">
    <a href="assets/screenshots/launcher-dark.png" aria-label="Open full-size dark theme screenshot">
      <img src="assets/screenshots/launcher-dark.png" alt="Dark desktop launcher with a blue-to-pink accent, diff selected, and matching wallpaper" width="1280" height="800" loading="lazy">
    </a>
    <figcaption><strong>Dark.</strong> The launcher uses the dark palette with the selected command and available actions in the same layout.</figcaption>
  </figure>
  <figure class="rang-shot">
    <a href="assets/screenshots/launcher-light.png" aria-label="Open full-size light theme screenshot">
      <img src="assets/screenshots/launcher-light.png" alt="Light desktop launcher showing the same diff selection and command results on a white card" width="1280" height="800" loading="lazy">
    </a>
    <figcaption><strong>Light.</strong> The same test scenario in the light palette. Both images show the real desktop launcher, not a design mockup.</figcaption>
  </figure>
</div>

## Change your settings

- `rang theme --json` inspects the current theme without writing anything.
- `rang theme os-dark` or `rang theme os-light` selects a normal theme.
- `rang theme contrast` selects high contrast.
- `rang ui scale 1.5` sets the scale between 1.0 and 2.5.
- `rang ui motion off` disables animations; `rang ui motion on` restores them.

Every command accepts `--json`. The object has `theme`, numeric `scale`, boolean
`high_contrast` and `gradient`, `motion_ms` (120 or 0), and `palette` (the named sRGB
colours). Launcher consumers should read these tokens instead of defining colours themselves. On a selected
row use foreground for all text. The fin is decorative and never carries text. The
foreground/muted/accent/warning/error/success against background/card and foreground against
selected must have contrast >= 7:1; the console box line against background >= 3:1.

The user's settings are under the product directory in `XDG_CONFIG_HOME` (or
`~/.config`). `theme/ui.conf` stores theme, scale and motion. The generated `theme/`
directory is an atomic pointer to one of two managed snapshots, and contains `foot.ini`, `launcher.ini` (the window of the launcher), `sway.conf`, `swaynag.conf`, `mako.conf`, `swaylock.conf`,
`tmux.conf` and `console.palette`. Updates are serialized; if fragment generation fails, the previous snapshot stays active. These are managed files. User-authored application
configuration is never overwritten. A consumer can include the relevant fragment,
or pass the generated file to the respective program as its config. The console palette
contains the Linux VT escape sequences, for use on a real virtual terminal only. ANSI
red/green (entries 1/2 and 9/10) are readable error/success text; the card and selected
backgrounds occupy the less commonly used magenta/cyan slots 5/6. Foot 1.28 reads the
generated `[colors-dark]` section for every selection.

If managed settings are damaged, inspection reports the error, a new session warns once
and uses the embedded dark palette, and an explicit theme/scale/motion command repairs
the managed snapshot. Unspecified settings reset to defaults; an unmanaged pointer
is not overwritten.

The desktop session writes the fragments anew when it starts and includes those of sway,
foot, the launcher's window and swaynag (`cli/data/session/`). This command does not restart applications or change
unrelated user configs. Changes to the generated configuration take effect when consumers load it. A new tmux server started by `rang session` uses the selected canonical palette; an existing server and the user's own tmux configuration are left alone.

Run `python3 test/theme-contrast.py` on a checkout to verify all pairs with the
WCAG relative luminance formula. The task's VM test also plants a contrast failure and
checks machine-readable CLI output and settings persistence.
