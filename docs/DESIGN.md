# Wren design

How Wren looks and why, for anyone adding a screen or a window. The colours are in
`crates/ld-app/src/ui/theme.rs` and the controls in `controls.rs` beside it. Use those rather than
egui's own widgets or a colour written in place.

## In short

- **Calm.** The song is the brightest thing on the screen.
- **Rounded.** Panels, buttons and items have soft corners. Nothing has a hard outline.
- **Few things at once.** One main button in a window. What is rarely needed is in a menu.
- **One place for each thing.** The table below says where a new control goes.

## Where things go

| Place | What belongs there |
|---|---|
| Transport bar | What is used while playing or recording. Groups are split by thin lines, and a switch has its word under it where there is room |
| Track header and mixer strip | What is changed all the time: volume, pan, mute, solo, arm, effects |
| Sidebar, **Track** and **Item** tabs | Every other setting of the track or item that was clicked last |
| Sidebar, **Song** tab | Settings of the whole song and its folder |
| Menus | Actions, in groups of up to six. What is on or off is apart from what opens a window |
| A window | What needs room or an answer, such as effects, notes and rendering |

A setting that opens in the sidebar has no window of its own. The dock fits beside the
sidebar in every window size: what does not fit is left out only if the **Song** tab has it.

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

- **Violet** is for what is switched on and for the main button. It is the accent a new Wren
  has; **Options > Appearance** offers five more. An accent changes only these colours, and
  none is near red. Code still says `violet`, whichever is chosen.
- **Red** is for recording, and for nothing else that is not an error.
- **A track's colour** marks its dot, fader, meter and items.
- Violet text on dark is nearly white with a little violet in it: a pale lavender reads as faded.
- Text has a contrast of at least 4.5 to 1 with what is behind it. A test in `theme.rs` checks
  the main pairs in both looks with every accent.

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

- Movement answers something the user did and is over in less than half a second.
- **What lies side by side slides.** The sidebar's tabs and the two screens come in from the
  side they lie on and push the one before out (`motion.rs`). The thumb of a switch glides
  the same way, its front edge a little ahead (`theme::slide`).
- What travels moves as on a spring that does not swing (`theme::spring`): it gathers speed,
  then settles. What lights up or fades eases out.
- Nobody waits for a slide. Everything can be clicked where it will be from the first
  moment, and turning back half way goes on from where things are.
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
