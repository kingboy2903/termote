# Themes

Status: built. Scope: the GPUI desktop app only (`crates/app/src/theme.rs`, Settings → Appearance in
`crates/app/src/workspace/settings_view.rs`). The PWA and the Wails app are unchanged.

## Goal

Light and Dark come from the PWA's neutral style. Some people need something in between. Dark's near-black
`#1a1a1d` with a black terminal is too dark for them, and Light's large bright surfaces make eye floaters stand out.
This adds two themes:

- **Soft dark**: a built-in theme with calm mid-dark surfaces, off-white text and muted colours. Nothing in it is
  bright or black.
- **Custom**: starts from Dark, Soft dark or Light, and lets you give each part of the window a colour of its own.

## What the values are based on

These are design choices, not medical advice:

- Floaters show most against a bright, uniform background, such as a white wall, a clear sky or a light screen
  ([Mayo Clinic](https://www.mayoclinic.org/diseases-conditions/eye-floaters/symptoms-causes/syc-20372346),
  [National Eye Institute](https://www.nei.nih.gov/learn-about-eye-health/eye-conditions-and-diseases/floaters),
  [Yale Medicine](https://www.yalemedicine.org/conditions/eye-floaters)). So no surface is bright: every
  background's relative luminance is under 0.06, and dialogs, menus, cards, code blocks and the terminal stay dark
  too.
- Dark-theme guidance (Material Design's dark theme) uses dark grey rather than black, and off-white rather than pure
  white text. This avoids the glare and halo of very high contrast, and keeps saturated accents from vibrating on
  dark surfaces. So the main surface is a grey-blue `#2b2f34`, the text is `#d6d9dc` at about 9.5:1 (Dark is 10.1:1,
  white on black is 21:1), and the accents are the dark theme's own with their saturation cut to 55% and their
  lightness held between 62% and 70%.
- WCAG 2 AA asks 4.5:1 for body text. Every text colour meets it on every surface it is drawn on, including muted
  and subtle text, links and status colours.
- The surfaces are a few small steps apart (`#272a2f` to `#363a41`), and the borders are subtle (1.3:1 and 1.65:1
  against the window). Panels read as one calm area, with no bright edges or high-contrast stripes. The selection
  is the accent at 28% opacity, so it shows without glaring.

## Soft dark

| Role                                   | Colour                                  |
| -------------------------------------- | --------------------------------------- |
| Window, Chat, Files                    | `#2b2f34`                               |
| Panels: workspaces, agents, tabs, rail | `#30343a`                               |
| Agent messages                         | `#30343a`                               |
| Menus, dialogs, cards, typing area     | `#363a41`                               |
| Your messages                          | accent 10% on Chat                      |
| Code blocks, tables, tool output       | `#272a2f`                               |
| Terminal background / text             | `#282c31`/`d0d3d6`                      |
| Text / muted / subtle                  | `#d6d9dc`/`aeb3b9`/`a5abb1`             |
| Borders / strong borders               | `#3c4148`/`4a5058`                      |
| Accent (Follow style) / text on it     | `#8fa8c8`/`1f2226`                      |
| OK / warning / danger / info           | `#8cc49a` `#d9b46a` `#e39490` `#8fb3d9` |
| Overlay under a dialog                 | `#1a1c1f` at 50%                        |

Contrast ratios (WCAG 2), each on the window, panels, menus, your messages, code blocks and the terminal:

| Colour | Window | Panels | Menus | Your msg | Code | Terminal |
| ------ | ------ | ------ | ----- | -------- | ---- | -------- |
| Text   | 9.5    | 8.8    | 8.1   | 8.0      | 10.2 | 9.9      |
| Muted  | 6.4    | 5.9    | 5.4   | 5.4      | 6.8  | 6.7      |
| Subtle | 5.8    | 5.4    | 4.9   | 4.9      | 6.2  | 6.1      |
| Accent | 5.5    | 5.1    | 4.7   | 4.6      | 5.9  | 5.8      |
| Danger | 5.7    | 5.3    | 4.8   | 4.8      | 6.1  | 6.0      |

Terminal text is 9.3:1, and button text on the accent is 6.5:1. The terminal's ANSI colours are muted too. Each
reads at 4.5:1 or more on the terminal, except bright black (comments, hints), which reads at 3.7:1. The accents a
user can pick are softened the same way, and each still meets 4.5:1. The avatar and tab group colours are deep
muted tones under off-white letters (`#e4e6e8`, 4.2:1 or more). The tests check all of these ratios
(`theme::tests::soft_dark_is_mid_dark_and_readable`).

## Custom

Settings → Appearance → Theme → Custom shows two more rows under the theme:

- **Start from**: Dark, Soft dark (the default) or Light. A part without a colour of its own keeps its base's
  colour.
- **Colours**: the parts, each with a swatch, its name and its hex value (`(base)` when it is the base's). A click
  opens the part. You get a hex field, a small palette of presets that suits the base (dark tones on a dark base,
  light ones on Light), the part's contrast and, when the part has a colour of its own, Reset. Under the list,
  "Reset all colours" removes every part's own colour. Above the list, one line gives the text's lowest contrast
  on any background, and where it is lowest. It turns into a warning under 4.5:1.

The parts, in order:

| Part                     | What it colours                                                        |
| ------------------------ | ---------------------------------------------------------------------- |
| Left panel (workspaces)  | The sidebar                                                            |
| Agents panel             | The Agents list under the workspaces                                   |
| Tab bar                  | The header with the tabs                                               |
| Accent                   | Buttons, links, the selection, the terminal cursor; text on it follows |
| Chat background          | The Chat and a thread's panel                                          |
| Your messages            | Your bubbles, and a command sent from a shell's Chat                   |
| Agent messages           | The agent's answer cards                                               |
| Typing area              | The message box, and the Chat's other text fields                      |
| Code blocks and tables   | Code, tables, tool input and output, a shell command's output          |
| Right rail               | The vertical rail on the right (views, Settings)                       |
| Files and Git panels     | The side panels                                                        |
| Menus, dialogs and cards | Menus, dialogs, tooltips, cards, hover                                 |
| Window background        | Everything else; the other panels' surface is derived from it          |
| Text                     | The interface's text                                                   |
| Muted text               | Hints and times; subtle text is derived from it                        |
| Borders                  | Borders; strong borders are derived from them                          |
| Terminal background      | The terminal (and the active tab, the pane strip, a file's text)       |
| Terminal text            | The terminal's default text colour                                     |

A user message that shows the accent's tint follows a custom accent, unless "Your messages" has its own colour.

### Values and checks

- The hex field takes `#rrggbb`. A complete value shows at once, and Enter also takes `#rgb`. Anything else is
  refused with a message, and nothing changes.
- The text stays readable. A colour is refused when it would leave the interface's text under 3:1 on a background
  (a background part, or Text), or the terminal's text under 3:1 (Terminal background or text). The message gives
  the ratio and says what to change first. Between 3:1 and 4.5:1 the colour is taken, with a warning that shows
  the ratio. Muted text, the accent and the borders only warn. Every preset is allowed on its base (a test checks).
- Each change is drawn at once, and saved in the app's settings file (`settings.json`, in `%APPDATA%\Termote GPUI`
  on Windows), written off the UI thread.

## Saved settings

```json
{
  "theme": "custom",
  "dark": true,
  "custom_theme": { "base": "soft-dark", "colors": { "chat": "#2e3238", "user_msg": "#3a4048" } }
}
```

- `theme`: `light`, `dark`, `soft-dark` or `custom`. A file without it, or with an unknown value, takes Dark or
  Light from `dark`, as before.
- `dark` is still written: whether the theme's base is dark. Older builds read only this key.
- `custom_theme.colors`: `#rrggbb` by part id (`sidebar`, `agents`, `tab_bar`, `accent`, `chat`, `user_msg`, `ai_msg`,
  `composer`, `code`, `rail`, `side`, `raised`, `window`, `text`, `muted`, `border`, `term_bg`, `term_fg`). When the
  file is read, an unknown part or a value that is no colour is dropped, an unknown base becomes Soft dark, and
  `#ABC` is written `#aabbcc`.

## How it is drawn

`Theme::from_settings` builds the whole theme once: the base, then each part's colour in the order above. The
result is set as a GPUI global. A change of theme or colour builds it again, notifies the terminals and the window
once, and saves. Drawing only reads the global, so nothing is computed per frame. The terminal draws with the
theme's `Palette`: its background, text, cursor and ANSI colours.

Colours that used to bypass the theme now follow it:

- the white of avatar letters, tab group chips, the image badges in the composer and the Settings switch's knob
  (`on_color`: off-white in Soft dark);
- the black overlays under dialogs and the new-agent sheet (`overlay`);
- the Chat, thread and side panel backgrounds, which now use their own parts instead of the window's.

## Not done

- No colour picker: GPUI has none. You use the hex field and the presets; there are no HSL sliders.
- The syntax colours of the Files viewer and the diff colours follow the theme's status colours (ok, warn, danger,
  info). A custom theme does not set them one by one.
- The terminal's 16 ANSI colours come from the base; a custom theme sets only the terminal's background, text and
  (through the accent) cursor.
