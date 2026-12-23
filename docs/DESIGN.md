# Wren design

How Wren looks and why, for anyone adding a screen or a window. The colours are in
`crates/ld-app/src/ui/theme.rs` and the controls in `controls.rs` beside it. Use those rather than
egui's own widgets or a colour written in place.

## In short

- **Calm.** The song is the brightest thing on the screen.
- **Rounded.** Panels, buttons and items have soft corners. Nothing has a hard outline.
- **Few things at once.** One main button in a window. What is rarely needed is in a menu.

## Colour

Each colour has a job, the same in both looks.

| Job | Dark | Light |
|---|---|---|
| Behind everything (`desk`) | `#151518` | `#E9E7F0` |
| Panels (`island`) | `#1E1E22` | `#FBFBFE` |
| Buttons on a panel (`raised`) | `#2A2A30` | `#EEECF5` |
| Text (`text`) | `#EDEDF1` | `#211F2E` |
| Labels and hints (`dim`) | `#B4B4C0` | `#555268` |
| Chosen text (`violet_text`) | `#E4DFFF` | `#4230B0` |
| On, chosen, main button (`violet`) | `#9B8CFF` | `#6A57E0` |

- **Violet** is for what is switched on and for the main button.
- **Red** is for recording, and for nothing else that is not an error.
- **A track's colour** marks its dot, fader, meter and items.
- Violet text on dark is nearly white with a little violet in it: a pale lavender reads as faded.
- Text has a contrast of at least 4.5 to 1 with what is behind it. A test in `theme.rs` checks
  the main pairs in both looks.

## Type

Inter, built into the program: Regular for text, Medium and SemiBold for what matters more. Inter
Display is for headings, and its Light weight for very large figures such as the tempo. What matters
is set heavier, not only in a brighter colour. Figures that change while playing are drawn
with equal widths (`theme::paint_tabular`), so they do not jitter.

## Shape and depth

- The window is a plain background with rounded panels on it, told apart by shade.
- Only what floats has a shadow: the transport bar, menus, windows and messages.
- Buttons are pills. Icons are drawn in code (`controls::Icon`), so they are sharp at any size.

## Movement

- Movement answers something the user did, eases out, and is over within about a quarter of a second.
- A value that changes from the keyboard changes at once.
- Nothing moves by itself except what plays or records.

## Windows and words

- A heading, one line saying what the window is for, then rows with the label on the left.
- The main button is at the bottom right with Cancel beside it. Enter does it and Esc cancels.
- A problem is explained under the field that has it, and says what to do.
- Buttons say what happens: **Create**, **Save**, **Render...**. Three dots mean another window comes.
- Text comes in short groups, not in paragraphs.

## The New project window

It comes up over the dimmed program in 0.22 seconds with the name already selected, so typing
replaces *Untitled* and Enter creates the project.

| Row | What it does |
|---|---|
| Name | Names the folder and the file. A name that cannot be used is explained at once. |
| Location | The folder the project's folder goes in. **Change...** picks another, which is remembered. |
| Tempo, Time | Set the grid and the click from the start. |
| Folder picture | Shows the folders that will be made, and changes as the name is typed. |

The first save of work begun without a project uses the same window, called **Save project**, without
the tempo row.

## Checking a change

The `ui-test` build saves a picture of Wren's own window. Look at each change in both looks and in a
small window:

```powershell
wren project.wren --screenshot out.png --show new --theme light --size "900,560"
```

The options are listed at the top of `crates/ld-app/src/ui/screenshot.rs`.
