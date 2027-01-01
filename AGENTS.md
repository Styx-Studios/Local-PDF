# AGENTS.md — Local PDF

Independent fork of pdfcraft (ArtCraft), rebranded for João's Local suite.
Pure Rust + egui. No account, no telemetry, no dependency on third-party servers.

## How work reaches `main` (common to every Local app)

This repository is one of the Local apps. The suite-wide rules live in the maintainer's private
`dev-notes` repository (`AGENTS.md`, `MEMORY.md`, `docs/git-protocol.md`, `docs/planos/padrao-craft.md`).
**If you are an agent and that repository is not on this machine, stop and ask the maintainer before
changing anything:** the rules below are the summary, not the whole.

- **Never in the main checkout.** Work in a worktree `<root>/worktree-claude/<repo>-<topic>` on a
  branch `claude/<topic>`, created from an up-to-date `origin/main`; push the branch. The main
  checkout stays clean on `main`. Nothing is committed directly to `main`.
- **Commits:** in Portuguese, one intent per commit, no `Co-Authored-By`. Everything published in the
  repository (README, ROADMAP, docs, code comments, this file) is in English.
- **Local gate before every push:** `cargo xtask ci` (format, clippy with `-D warnings`, build, unit
  and kittest tests, the app's own checks, `cargo deny`, the `local-libs` mirror check). Never
  `cargo fmt --all`: it reformats the vendored code in `libs/`. Changed `packaging/`? The gate still
  runs: tests read the `.wxs`, `.desktop` and metainfo files.
- **Release only through `release.sh`** (`Styx-Studios-Crates/scripts/release.sh <app> <branch> <X.Y.Z>`
  in `dev-notes`): it merges the green branch, bumps the version, waits for CI on `main` and pushes
  the tag; GitHub Actions builds and publishes. Never create a tag or a release by hand. Changes that
  do not alter the binary (docs, this file, README, workflows, `deny.toml`) need no release: open a
  pull request from the `claude/<topic>` branch, wait for green CI and merge it; no version bump, no tag.
- **Delivery standard** for code and UI:
  - a clean-context review of each unit before the next one;
  - a test that fails without the change for every bug, and a test for every new function;
    `cargo test` never reads or writes the user's real settings, files or AI connections;
  - UI: a visual pass in light and dark, at the window's minimum width and at about 1100 px, using
    mouse **and** keyboard;
  - accessibility: every new or touched control has a name, the right role and works from the
    keyboard (visible focus, Tab order, Enter/Space, Esc), with an automatic kittest check on the
    AccessKit tree;
  - docs that the change made false (README, ROADMAP, this file) fixed in the same change.
- **Dependencies:** every added, removed or updated dependency needs the committed `Cargo.lock` and a
  line in the suite's dependency inventory (kept in a private repository of the organization). No git dependencies.
- **Shared code** (`craft-update`, `craft-mcp`, `craft-ai-ui`, `craft-icons`, `craft-palette` under
  `libs/craft-libs/crates/`, the fonts under `assets/craft-fonts/`, and `libs/local-ai/` where the app
  has it): these are mirrors of `Styx-Studios/local-libs` and `Styx-Studios/local-ai`. Change them at
  the source and sync; `scripts/check-mirror.sh` fails otherwise.
- **Secrets:** never read, copy or print keys, keystores, passphrases or `.env` files.

## Rules
- **No git sources:** no dependency may point to `git+` (CI checks this).
  Everything comes from crates.io (pinned by the lock) or from `libs/`/`vendor/` (vendored).
- **Disk:** on the maintainer's workstation the `target/` policy of `dev-notes` (`MEMORY.md` §4) applies; elsewhere, `cargo clean` when done.

## Structure
- `crates/` — engine and modules (`localpdf-*`)
- `apps/localpdf` — desktop app; `apps/localpdf-cli` — CLI/MCP
- `libs/` — vendored forks: `craft-libs`, `egui`, `winit`, `winprint.rs`, `local-ai`
  (BYOK — API key/config, consumed by `crates/ai`; source in
  `C:\Dev\Styx-Studios-Crates\local-ai`)
- `vendor/` — third-party patches (hayro, lopdf, vello_common, provenance winit/egui-wgpu)
- `packaging/` — Windows (WiX/MSI), Linux (AppImage/deb/rpm/FHS tar with `install.sh`), Arch (PKGBUILD), macOS
- `scripts/check-mirror.sh` — checks the crates and assets (`craft-fonts`) mirrored from `local-libs` against the source (CI and `xtask ci`)
- `xtask/` — build/CI tasks (`cargo xtask ci`, `fmt`)

## No test touches the system of whoever runs it
The clipboard, the printers, the file dialogs, the certificate stores, the file manager, the updater's folders and
the AI connections are reached only through `crates/ui-egui/src/system.rs`, with a `System` that only
`LocalPDFApp::use_system` makes and only `main` calls. An app made by `LocalPDFApp::new()` has none: its clipboard and
its list of printers are empty, a file dialog is answered as if cancelled, a print job is refused.
`system_tests.rs` holds the sources to it by their text; a new way to the system goes in `system.rs` and in its list.
Never try it out by removing a refusal: the day it fails, it is the clipboard of the person at the computer that goes.
The folders of the settings and of the data are asked for by `main` alone, which hands them on (off Windows,
`settings_dir` can make one and copy the settings there). A test's files go in a folder of its own that a `Drop` removes. Read only, and left as they are: the installed fonts, the
display devices, a GPU device (two tests of `apps/localpdf`), the certificate store (`crates/sign`) and the list of
printers (`crates/automation` and `craft-print`).

## Opening the window (`apps/localpdf/src/main.rs`)
- **The first statement of `main` answers the OpenGL probe**, and nothing may come before it: the copy of the app that
  tries the driver runs `main` down to there. `main_answers_the_opengl_probe_first` checks the source, and
  `tests/opengl_probe_copy.rs` runs the copy (only once the source has passed). An option the app does not know ends it
  with code 2 before anything with an effect (`OPTIONS` in `crates/ui-egui/src/lib.rs` is the list); `--` alone is no option.
- **Windows, wgpu:** `craft_platform::graphics::Launch` chooses the backends (DirectX 12 with the system's own shader
  compiler; OpenGL only where DirectX 12 has no usable GPU and the driver loads in a copy; `WGPU_BACKEND` decides alone), starts a
  second time when the first fails (after a GPU with DirectX 12, with whatever else there is besides the adapter that
  failed: OpenGL, another GPU, the CPU), gives eframe's own OpenGL renderer (glow) the last try (`last_start`,
  `glow_comes_last`), tells the person in the language of the preferences (`language.rs`; on
  stderr with `--control`) and writes `graphics.log` in the data folder.
- **What stays the app's own** (`configure_gpu`): which GPU draws, among those listed: the one the Wayland compositor uses,
  or the one with the primary display, or the integrated one (`pick_adapter`); in the second start after a GPU that
  failed, and only there, a DirectX 12 GPU without a monitor where another has one goes after OpenGL and the CPU (#378); the real texture limit; no check of
  indirect draws; DirectComposition on Windows. `Launch` keeps an app's selector, so its own order of adapters is not used.
- **Not through `Launch`:** `PDFCRAFT_RENDERER=gl`, and every start off Windows (wgpu, then eframe's glow renderer).
- **No last start with glow** when `WGPU_BACKEND` or `PDFCRAFT_RENDERER=wgpu` chose, and never with an OpenGL driver that
  ended the copy of the app that tried it: loading it would end the app too.

## Closing the app (`crates/ui-egui/src/closing.rs`)
- **An update** closes through the normal path, whose question covers documents alone, so it waits while
  `open_work` gives a reason, which the card says in the app's language: an unsaved document or something typed on its pages; the question about saving; a password typed; images
  being imported; a file dialog; a dialog with something typed or chosen (`holds` is an exhaustive match: a new dialog has
  to be placed); the AI's connections; files in Combine; the button of the mouse down; a comment, a reply, a polygon or a bookmark's name being
  written, or a measurement begun, in the document in front; a request to the AI; printing, exporting, OCR, optimizing, an action, a copy of the whole text.
  Everything there ends by itself or is on the screen. Background work that says nothing new for 10 minutes stops counting.
- **What was begun counts as a change of the document** in every close (`drafts.rs`, `has_unsaved_work`): a comment typed, on
  the page or in the open panel, and a measurement with the points it needs. Save makes the edits before it writes, as one step to
  undo; when the document refuses them, all stays as it was. A save in the middle of the work leaves it alone, and the text
  being typed on the page open with its cursor.
- **A Save that fails while closing** asks again with the reason (`ask_again`), as a new question: the key that answered the
  last one doesn't answer it. A field that refuses what was typed is shown instead, to be put right there.
- **The app's question about saving** goes through `ask_to_save`, which puts away what would cover it or take its keys: the
  update's offer, open menus and lists, the palette. A minimized window draws nothing, so Close on its taskbar button brings it
  back with the question (`attend_save_prompt`).
  If the document changes after an update was accepted, that question comes up as in any close, and the update waits for the
  window to close; its helper gives up after 30 minutes.
- **The end of the Windows session** asks nothing: `on_session_end` writes the changed documents to the recovery folder, at
  each phase and only what changed, and the next start offers them. A snapshot the disk refused is tried at the next phase or
  the next autosave. It has no time limit of its own: Windows gives about 5 seconds, which a very large document on a slow disk can exceed (the
  previous snapshot then stays whole).
- **A snapshot of a document saved or closed** that the disk does not let go of (another program has it open) is logged and
  tried again at each autosave and on the way out; if it is still there when the app ends, the next start offers it.
- **What a close still loses.** An update: a question typed and not sent to the AI, and the conversation; a comment or reply
  typed in a panel that is not showing, the first point of a measurement and the points of one whose tool is no longer chosen; work stopped for more than 10 minutes. The end of the session: that, and
  what is not yet part of the document (a field, a text box, a comment, a measurement), any dialog, and work in the background. A power
  cut or a crash: also up to 60 seconds of changes, the autosave's interval.

## The keyboard, dialogs and menus
- **One question per key press** (`answer_keys.rs`): Enter, Space, Esc and the letters answer a question only when pressed
  after it came up. A key held from the question before, from the button that opened it or from a dialog of the system
  answers nothing. A new `Modal` goes through `widgets::show_modal` or `show_question`; a test counts them.
- **A shortcut held down runs once** (`registry_shortcuts`), but for undo, redo and the steps through tabs and views
  (`REPEATED`). A plain key that deletes and leaves something else to delete in its place uses `answer_keys::take_press`.
- **What holds the keyboard is drawn in full screen too:** that branch of `ui` has its own list of what it draws.
- **The document hears plain keys through `doc_keys.rs` alone** (`free`, `kept`): never with a dialog or a menu open, even
  with nothing focused. A new `egui::Area` has to be placed in its lists, and one that is a menu calls `doc_keys::menu`.
  What a menu item stands for (Edit ▸ Copy, Delete…) is pressed once the menu has closed (`chosen_keys` in `menus.rs`): in
  the frame of the click the menu still has the keys. A text field keeps the focus while the menu bar is in use, `Esc`
  included, and hears no key while a menu is open.
- **What is being typed is known by its page's number**, so it goes into the document (`commit_typing`) before anything that
  could move it or read without it: every command of the menus but those of `leaves_typing`, every edit that reaches past one
  page (`apply_edit`), undo and redo, and every reader of the document's bytes. Refused, the command doesn't run.
- **`Esc` ends an edit on the page and keeps the text**, as a click outside does; undo gives it up. A form field is the
  exception: `Esc` there goes back to its value.
- **Undo in a text field** (`field_undo.rs`): a button that writes in a field calls `TextEditState::record_edit`; every
  password field goes through `field_undo::secret`, which forgets what was typed once the field is gone (a test counts them).
- **`Ctrl+V` is an event or a key, never both** (`paste.rs`): egui sends the text or the picture it found, and the key only
  when it found neither (copied files, an empty clipboard). No release follows an event.
- **Copied pages can't go on the clipboard**, so the shortcut pastes them only while nothing was copied after them, in any
  program (`paste::LastCopy`): on Windows by the clipboard's count of its changes, never because it is empty.
- **A slider with steps is made by `widgets::stepped`**: egui's own rounds the number as soon as it draws it.
- **The window's own buttons** (GNOME on Wayland) are drawn again over a dialog, with `Sense::CLICK`: no focus.

## Preferences
Written when they change, and not only at the exit (`prefs_save.rs`): 0.3 s after the last click or key, through eframe's
storage (temporary file and rename). The places in the documents and the last session wait for the exit.
`LOCALPDF_CONFIG_DIR` puts every folder of the app in one place, for tests in a window (`docs/development.md`).

## Agent-native (MCP)
The app can be driven by an agent in two ways: `localpdf-cli mcp` (headless, the ~141 tools of
`crates/automation`) and `localpdf-cli mcp --connect CONTROL_FILE` (live: the app opened with
`localpdf --control FILE`, over loopback TCP with a token in the file). Live mode is served by the
shared crate **`craft-mcp`** (`libs/craft-libs/crates/mcp`, source in the `local-libs` repo, mirrored
by `sync.ps1 -Crate mcp`); headless stays in `crates/automation`. `run --script` accepts a JSON
array or JSON Lines; `tools --search TEXT` filters the catalogue. Docs: `docs/mcp.md`.

## Build
```
cargo build --locked          # debug
cargo test --locked           # tests (the vendored sources are always used: .cargo/config.toml, same as CI)
cargo xtask ci                # the local gate: fmt, clippy, tests, layers, assets,
                              # cargo-deny, local-libs mirrors, parity
packaging/windows/package.ps1 # MSI + portable (Windows)
packaging/linux/package.sh    # AppImage/deb/rpm/tar (Linux)
```


## Upstream and the `C:\Dev\storytold` folder

Mentions of `storytold/*` in code, comments, docs and attributions (NOTICE/ATTRIBUTION) are historical reference and a license obligation. **Nothing** is read from `C:\Dev\storytold` in build, test or release: everything comes from the repo itself (crates.io pinned by the lock + vendored `libs/`/`vendor/` + CI that fetches craft-fonts/craft-i18n from GitHub). That folder exists only as a local reference for the `sync-upstream` skill.
