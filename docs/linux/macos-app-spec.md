# Freefall macOS app: spec for the Linux port (Rust, egui/eframe, SNI tray)

This spec was written from the source. Paths are relative to `/home/leo/workspace/freefall`. `A=app/Sources/FreefallApp`, `C=app/Sources/FreefallClient`, `K=app/Sources/FreefallCore`, `R=clients/core/src`. Strings in "quotes" are verbatim. `{x}` marks interpolation.

> Repo state: `clients/linux-app` is a skeleton. Its `src/main.rs` only does `println!("freefall-app skeleton")`. Its Cargo.toml already depends on eframe 0.38 (glow, x11), ksni 0.3.9, core and freefall-linux (`clients/Cargo.toml`). `clients/linux` has stubs only: `real_backends()` returns Err "not built yet" (`clients/linux/src/lib.rs:29`).

---

## 1. App shell

### 1.1 Launch and lifecycle (`A/main.swift`)
- Entry (`main.swift:233-242`): with `--shot NAME`, render a screenshot (§1.6). Otherwise run as an accessory app (`setActivationPolicy(.accessory)`): no Dock icon, LSUIElement.
- A hidden main menu exists only so Cmd-V/C/X/A/Z reach text fields (`main.swift:28-47`). Items: "Quit Freefall" (q), and an Edit menu with "Undo", "Redo", "Cut", "Copy", "Paste", "Select All". On Linux, egui text fields get Ctrl+V natively; no equivalent is needed.
- `applicationDidFinishLaunching` (`main.swift:49-85`):
  1. Install the menu and create the status item (square length): icon `StatusIcon.image(running:false)`, accessibility label "Freefall", tooltip "Freefall: hold ⌃Space to talk". A click toggles the popover.
  2. Popover behavior `.transient` (closes on outside click). Content is `PopoverView` with openSettings → `show("settings")` and openHistory → `show("history")`.
  3. Overlay: `overlay.model.visible = showBuddy`, `followPointer = followCursor`, `overlay.show()`.
  4. Observers:
     - `$label` → icon `running = label != .idle`, then refreshIndicator (async).
     - `$status`, `$live`, `$captureMode`, `$privateApp` → refreshIndicator.
     - `$listening` → refreshIndicator.
  5. `state.showDisclosure = { if onboarding window not visible → show("disclosure") }`.
  6. Global hotkey Control+Space (Carbon `RegisterEventHotKey`, kVK_Space + controlKey). Press calls `state.startListening()`; release calls `state.stopListening()` (`main.swift:81-83, 204-229`).
  7. If `!onboarded`, show onboarding; else `state.connect()`.
- `applicationWillTerminate`: `state.session?.close()`, then `state.brain.stop()`. This stops only a brain the app started (`main.swift:87-90`).

### 1.2 Menu-bar indicator (`main.swift:94-110`)
`word = label == .idle ? "" : ", {label.word}"`.
- **Connected**:
  - Variable-length item, image leading.
  - Title " " + `state.menuBarTitle` (one leading space).
  - Tooltip "{sendingText}. Hold ⌃Space to talk."
  - Accessibility label "Freefall{word}. {sendingText}".
- **Not connected**:
  - Square item, icon only, empty title.
  - Tooltip "Freefall: hold ⌃Space to talk. Not sending anything."
  - Accessibility label "Freefall{word}".

`menuBarTitle` and `sendingText` are defined in §3.4. Examples: "Screen → OpenAI", "Safari → OpenAI, Google", "Shared with OpenAI when you ask", "Stays on this Mac", "Private: no app picked". On SNI, use the tray title/tooltip (ksni `title` / `tool_tip`). Many hosts ignore the title, so also put the text in the tooltip and the menu.

### 1.3 Status icon (`main.swift:177-201`)
- 18×18 pt, drawn in flipped (top-left) coordinates.
- Drop outline: the DropShape (§4.4) scaled by `k = 14/28`, offset +2,+2.
  - Path: move (3,3); line to (18.43,7.34); arc centre (16,16) radius 9 from angle `atan2(7.34-16, 18.43-16)` to `atan2(18.43-16, 7.34-16)`, the long way round; close.
  - Stroke 1.4 pt, black.
- Idle: a template image (macOS tints it for light/dark).
- Running (`label != .idle`): the same outline plus a filled dot `#FF6233` (sRGB 1, 0.384, 0.2) in rect x13 y13 w4 h4 (bottom-right). Not a template.
- Linux: render ARGB pixmaps at 22/24/32 px. Use a light/dark outline, or follow the theme via an SNI icon name.

### 1.4 Popover
- 360 pt wide, attached below the status button (`preferredEdge .minY`), transient.
- Background: transparent so the system popover material shows, or `surface` when Reduce Transparency is on (`PopoverView.swift:34`).
- Screenshot mode draws `surface` with corner radius 14 and a 0.5 hairline stroke (`Shots.swift:21-24`).
- Linux: an undecorated, always-on-top egui viewport near the tray icon position (or the pointer), closed on focus loss.

### 1.5 Windows (`main.swift:117-174`)
`show(name)` closes the popover. If the window exists it is brought to the front and activated. Otherwise it is created, centered, `isReleasedWhenClosed=false`, keyed in `windows[name]`, and activated. Style is titled, closable and miniaturizable (not resizable).

| name | view | title | chrome | size |
|---|---|---|---|---|
| onboarding | OnboardingView(finish:) | "Freefall" (hidden) | full-size content, transparent titlebar, title hidden | 540×470 |
| settings | SettingsView | "Settings" (hidden) | full-size content, transparent titlebar, title hidden | 700×520 |
| history | HistoryView | "History" (hidden) | same as settings | 780×520 |
| disclosure | DisclosureView(done:) | "What Freefall sends" | normal titlebar | 480×250 |

The `onboardingDone` callback closes the window. For every window except "disclosure" it then calls `state.connect()`; accepting the disclosure connects by itself.

### 1.6 `--shot` mode (`A/Shots.swift`)
Usage: `FreefallApp --shot popover|onboarding|onboarding-model|onboarding-try|onboarding-instant|onboarding-share|onboarding-sayhi|settings|history|disclosure [--theme light|dark] [--frame-file PATH]`.
- No brain, no mic, no prompts.
- Forces the appearance from `--theme`.
- Builds sample state (`Shots.swift:84-117`):
  - status connected, label `.waiting`, mode background.
  - Active task id "9" "Search for Jev", started 6 s ago. Steps:
    - c1 `say "search for Jev"` / "Heard \"search for Jev\"" done, clocks [120,60,520,40,80,80]
    - c2 `click 712 116` / "Clicked the search field" done [90,40,610,60,210,130]
    - c3 `type "Jev"` / "Typed \"Jev\"" done [80,40,430,90,120,80]
    - c4 `click 852 116` / "Press Search" waiting
    - c5 `done "Check the results"` / "Check the results" todo
  - Done task "8" "Search for Jev", started 600 s ago, ended 591.6 s ago. Note "Typed Jev in Directory and pressed Search after the 3 s confirm. One result, Jev Lindqvist." Steps:
    - a1 `click 712 116` "Clicked the search field" [90,40,610,120,180,100]
    - a2 `type "Jev"` "Typed into the field" [80,40,430,90,120,80]
    - a3 `click 852 116` "Pressed Search" [90,40,410,3260,120,100] waited 3000
    - a4 `check "Results for Jev"` "Confirmed one result" [60,30,300,0,0,70]
  - "7" "Rename the Q4 deck in Finder" done (−7200 s, 14 s long, background).
  - "6" "Find the Kitehouse invoice in Mail" done (−14400 s, 22 s, dry-run).
  - "5" "Book Thursday 3 pm with Sam" stopped (−90000 s, 9 s, background).
- Variants:
  - onboarding opens the `.screen` page.
  - onboarding-model opens `.model`.
  - onboarding-try: provider Demo, `demo=.done(planned:4, said:"This is a dry run. I plan every click and key, and post nothing.")`, page `.tryIt`.
  - onboarding-instant: Demo, `demoInstant=true`, `.done(planned:1, said:"")`.
  - onboarding-share opens `.share`.
  - onboarding-sayhi opens `.sayHi` with `replied:true`.
- The window is floating and centered. After 0.8 s it prints `window {windowNumber} {x},{y},{w},{h}` and writes the window number to `--frame-file`. It exits after 4 s.

---

## 2. Screens (top to bottom, verbatim copy)

### 2.0 Shared components (`A/Components.swift`)
- **DropMark(size)**: DropShape filled with the idle body gradient, stroked white 90% at 1 pt.
- **Keycap(text, lit)**: mono 11, ink2, h-padding 6, height 20, background radius 5 `surface`, border radius 5 (lit: canopy 1.5; else hairlineStrong 0.5).
- **ModeSegments(mode, driveAllowed)** (`:34-65`):
  - Segments in order "Dry-run", "Background", "Drive", "Guide": HStack spacing 2, each flexible width, height 24.
  - Font 12; semibold when selected, else regular. Text ink; ink3 when disabled.
  - The selected segment has a radius-7 `surface` background with shadow black 8% r1.5 y1.
  - Track: padding 2, radius-9 `surfaceSunken`.
  - Drive is disabled when `!driveAllowed`: clicking does nothing; tooltip "Turn on Allow Drive mode in Settings first". Otherwise the tooltip is the mode note. Animation: snappy.
- **InputMode notes** (`:76-83`):
  - dry-run "Shows what it would do. Nothing is clicked."
  - background "Acts in your apps while you keep working. Your pointer stays put."
  - drive "Uses your real mouse and keyboard. Move to take over."
  - guide "Explains, points and draws. You do the clicking; it never acts."
- **StepGlyph(status, time)**, 16×16 (`:87-112`):
  - done: circle canopySoft plus a "checkmark" glyph 7.5 bold canopy.
  - active: canopySoft circle plus a 6 pt canopy dot with opacity `0.5+0.5*cos(time*4)` (1 with reduce motion).
  - waiting: circle stroke hold 2 pt, inset 2.
  - todo: circle stroke ink3 1 pt, inset 1.5.
  - failed: circle cutaway 14% plus "xmark" 7 bold cutaway.
- **SectionHeader(text, trailing)**: caption ink3, spacer, optional trailing view.
- **PrimaryButton**: font 12.5 semibold white, h-pad 12, height 28, radius 7. Vertical gradient canopyHi → canopy (pressed: → canopyDeep). Shadow canopy 35% r4 y2.
- **SecondaryButton**: 12.5 medium ink, h-pad 12, h 28, radius 7 `surface` fill, hairlineStrong 0.5 border; 0.7 opacity when pressed.
- **LinkButton**: callout (12) ink2 text only; 0.6 opacity when pressed.
- **CanopySwitch** (toggle style for Settings): label, spacer, then a capsule 32×19 (on: canopy; off: ink 12%) with a 17 pt white knob (shadow black 20% r1 y0.5, padding 1) aligned trailing or leading. Animation: snappy.
- **FormHeader(text)**: caption ink3.
- **formatDuration(s)** (`:185-190`): `<10` → "%.1f s"; `<60` → "%.0f s"; `<3600` → "%.0f min" (s/60); else "%.0f h".

### 2.1 Popover (`A/PopoverView.swift`), width 360
Order: header (pad h14 t12 b10), brainProblem, sending, askField, talkHint, mode, [Divider, Now], Divider, Recent, Divider, Footer. Dividers are tinted hairline.
1. **Header** (`:75-91`): DropMark 16; "Freefall" (headline 13 semibold ink); spacer. Status: 6 pt dot plus caption ink2 text:
   - off "Not connected" (ink3)
   - connecting "Connecting" (hold)
   - unreachable "Not reachable" (cutaway)
   - connected: label idle → "Ready" (landed); else `label.word` in `label.dot` colour (§4.2).
   Then a gear button ("gearshape" 13 ink2, 24×24, accessibility label "Settings") → openSettings.
2. **Brain problem** (only if `brainNote != nil && status != .connected`, pad h14 b10; `:49-63`): if unreachable, warning triangle 11 cutaway; else a mini spinner. Then the note (callout ink2, wraps, selectable) and a spacer. If unreachable, a "Retry" link → `state.connect()`.
3. **Sending** (only if connected): canopy dot 6, then `sendingText` (callout ink2, max 2 lines).
4. **Ask field** (`:93-119`):
   - Height 40, radius 8 `surfaceSunken`. Border: canopy 60% 1.5 when focused, else hairline 0.5. Padding leading 6, trailing 8.
   - Mic button 28×28:
     - listening: filled canopy circle, "mic.fill" white 11 semibold.
     - else: canopy 1.2 stroke ring, canopy mic.
     - Accessibility label "Stop listening" / "Talk"; tooltip "Talk: hold ⌃Space".
     - Click toggles start/stopListening.
   - TextField placeholder "Ask Freefall to do something", body 13, plain, bound to `state.draft`. Submit → `state.ask(draft)`.
5. **Talk hint** (pad t6): "Hold" (caption ink2), [Keycap "⌃Space"], "to talk from any app", spacer(≥4). Then "Instant: “scroll down”" (caption ink3, 1 line) with tooltip "Instant commands need no model: scroll down, next tab, zoom in, open Safari, again". Accessibility: "Talk shortcut: hold Control and Space, from any app".
6. **Mode block** (pad t10 b12, VStack spacing 7):
   - **Live row** (`:137-150`, pad b3): dot 6 (canopy if live, else ink3); "Live" (label 12 semibold ink). Subtitle (caption ink2, 1 line): live → `liveDetail ?? "Listening and watching"`; off → "Talk while it watches and acts". Spacer, small switch bound get `live` / set `setLive($0)`, accessibility "Live mode".
   - ModeSegments bound to `state.mode`, driveAllowed `driveConsent`.
   - Note (callout ink2): if the provider is scripted (Demo) and mode != guide, "The Demo model always runs as a dry run (or Guide): it plans and clicks nothing."; else `mode.note`.
7. **Now** (only if a task has state "active"; padding 14; refreshes every 0.25 s; `:163-200`):
   - SectionHeader "Now".
   - Card padding 10, radius 10 `surfaceSunken`.
   - Row: title (headline, 1 line), spacer, elapsed "m:ss" (`%d:%02d`, mono, monospaced digits, ink2). Stop pill: 7×7 cutaway square radius 1.5 plus "Stop" (label ink), h-pad 7, h 22, capsule `surface`, hairlineStrong 0.5, accessibility "Stop task" → `state.stop()`. Row pad b8.
   - Steps list: a 1 pt hairlineStrong vertical line at x=7.5 (padding v8) behind the rows. Rows (`:202-217`), height 24:
     - StepGlyph on a sunken circle.
     - Text: headline when active/waiting, else body; ink3 when todo, else ink; 1 line.
     - Right side: waiting → "in {countdown} s" (mono, hold). Else if totalMs > 0, "%.1f s" (mono ink3).
     - Steps insert from the top with fade.
8. **Recent** (padding 14, spacing 6; `:219-237`):
   - SectionHeader "Recent" with trailing link "See all" → openHistory.
   - Empty: "Nothing yet. Ask for something above." (callout ink2, h26).
   - Up to 3 non-active tasks, row height 26: StepGlyph (done if landed, else failed); title (body, 1 line, middle truncation); spacer; formatDuration (mono ink3); ago (caption ink3, width 34, trailing).
   - ago: `<3600 s` → "{max(1, s/60)} m"; `<86400` → "{s/3600} h"; else weekday "EEE".
9. **Footer** (pad h14 v9, spacing 14): links "History", "Settings", spacer, "Quit" (terminates the app).

### 2.2 Onboarding (`A/OnboardingView.swift`), 540×470, background `surface`
Pages in order: microphone, screen, accessibility, model, share, tryIt, sayHi. "Step N of 7".
- **Layout**:
  - Art band on top, height 260 for sayHi, 160 for model, 120 for share, 200 otherwise, clipped.
  - Content VStack: padding h32 t18 b22.
    - Progress row (pad b14): 7 capsules 16×3 spacing 4 (current canopy; earlier canopy 50%; later hairlineStrong), plus "Step {n} of 7" (caption ink3).
    - Title: display 26 semibold, tracking −0.4, ink, pad b8.
    - Body (if not empty): body ink2, max 2 lines, pad b 12 on the model page, else 18.
    - Page content.
  - Page transitions animate (soft).
  - Permissions are polled every 1 s while visible. When the current page's permission becomes granted, the page advances after 600 ms, but only if it is still the same page and still granted (`:46-52`, `C/PermissionAdvance.swift`).
- **Copy** (`:86-108`):
  - microphone: "Let Freefall hear you" / "Freefall hears you while you hold the talk keys, and all the time in Live mode. Your voice goes to the model you pick." Waiting text "Waiting for Microphone".
  - screen: "Let Freefall see your screen" / "While it is running, Freefall streams your whole screen to the model you pick, so it can see what you see and where to click." Waiting "Waiting for Screen Recording".
  - accessibility: "Let Freefall use your apps" / "Accessibility lets Freefall press buttons and type for you, and stop the moment you touch the mouse or keyboard." Waiting "Waiting for Accessibility".
  - model: "Pick a model" / "Any provider works. Your key goes to the login Keychain and is handed only to the brain Freefall starts on this Mac."
  - share: "What Freefall sends" (no body).
  - tryIt: "Try a dry run" / "Freefall looks at your screen and plans its steps. Dry run: it draws where it would act and clicks nothing."
  - sayHi: "Say hi" / "Hold ⌃Space and say hello. Let go when you are done."
- **Permission pages** (`:146-161`):
  - Buttons: "Open System Settings" (primary) → `PermissionsModel.open(pane)`, which requests the permission first if not yet determined. "Not now" (secondary) → next page. Pad b14.
  - Status row: granted → "checkmark.circle.fill" 12 landed plus "Done" (callout ink2); else a mini spinner plus the waiting text.
- **Model page** (`:169-219`):
  - Row 1: provider Picker (width 130, accessibility "Provider") over `BrainLaunch.providers` names: "OpenRouter", "OpenAI", "Anthropic", "Gemini", "Local", "Demo". Changing it sets provider, sets model to the provider's defaultModel, and resets the key draft. Then a TextField "Model" (mono, rounded border) bound to `state.model`. Pad b8.
  - If the provider has a key account:
    - key saved and not replacing: check 12 landed, "{ACCOUNT} saved in Keychain" (callout ink2), spacer, "Replace" link → beginReplacement.
    - else: SecureField "Paste your {Provider} key" (submit → save) plus "Save" (secondary, disabled unless the trimmed draft is non-empty).
  - If the save failed: "Could not save to Keychain. Try again." (caption cutaway).
  - keyHint (caption ink3, pad b12):
    - OpenRouter "One key for many models: openrouter.ai/keys"
    - OpenAI "platform.openai.com/api-keys"
    - Anthropic "console.anthropic.com/settings/keys"
    - Gemini "aistudio.google.com/apikey"
    - Local "Runs on this Mac with Ollama, no key needed"
    - Demo "A scripted model for a first look: no key, no network"
  - Buttons: "Continue" (primary) → next. If no key: link "Use the Demo model" → provider "Demo", model "demo".
  - `hasKey` = provider has no key account, or Keychain has the account.
  - A successful save calls `state.brainSettingsChanged()`.
- **Share page**: the `ShareConsent` view (§2.6), whose accept → next page.
- **Try page** (`:223-271`). Status row (min height 34, pad b12):
  - idle: icon "eye" if hasKey, else "bolt" (12 ink3). Text: hasKey → "Model: {providerSpec}"; else "No key yet? Instant commands like “scroll down” and “next tab” need no model." (callout ink2, 2 lines).
  - running: spinner plus `brainNote ?? (status==connected ? "Planning on your screen" : "Connecting")` (1 line).
  - done(n, said): check landed.
    - demoInstant: "“scroll down” ran instantly: no model, no key, no network. Dry run, so nothing moved. Try “next tab” or “zoom in” any time." (3 lines).
    - else: `(said empty ? "" : "“{said}”\n") + "Planned {n} step{s}. Nothing was clicked or typed."` (plural "s" when n != 1).
  - failed(why): "exclamationmark.triangle.fill" cutaway plus why (selectable, 2 lines).

  Buttons:
  - demo done: "Continue" (primary) → next; "Run again" (secondary) → runInstantDemo if demoInstant, else runDemo.
  - no key: "Try “scroll down”" (primary) → runInstantDemo; "Run a dry run" (secondary) → runDemo; "Skip" link. Both disabled while running.
  - has key: "Run a dry run" (primary); "Try “scroll down”" (secondary); "Skip" link. Both disabled while running.
- **Say hi page** (`:124-145`):
  - Keycaps: a small "control" over "⌃" (50×34), "+" (body ink3), a wide "space" keycap (96×34, leading-aligned).
  - Keycap style: small label 8 pt ink3, main label 15 medium (13 for wide) ink, h-pad 8, radius 8 `surface`. Border lit = canopy 1.5 while `state.listening`, else hairlineStrong 1.
  - Then (leading pad 6) "Your talk shortcut" (label ink) and "Works in any app. Also shown in the menu bar menu and Settings > Shortcuts." (caption ink2). Accessibility "Your talk shortcut: hold Control and Space. Works in any app." Pad b16.
  - Buttons: "Start using Freefall" (primary) → `onboarded=true; finish()`; "Skip for now" (link) → same.
- **Art** (`:300-373`):
  - Always light scheme. Background is the Altitude gradient (§4.1).
  - microphone: 3 concentric canopy rings (opacity 0.35/0.25/0.15, stroke 2, diameters 70/104/138) plus BuddyView listening, micLevel 0.5, scale 2.2.
  - screen: white 85% rounded card radius 8, 180×110, with 4 grey bars (black 12%, widths 120/140/90/130, height 5, spacing 7, top pad 14), shadow black 15% r10 y6. CornerBrackets canopy 2 pt at 206×136 (bracket arm 16). Buddy idle scale 1.6 at offset (94,52).
  - accessibility: white "Search" button (13 semibold, black 80%, pad h14, h30, radius 8, shadow black 12% r6 y3). Canopy ring 40 at offset (34,14), opacity 0.6. Buddy working scale 1.6 at offset (34+13*1.6−4, 14+13*1.6−4).
  - model: provider chips (12 semibold black 75%, pad h12, h28, capsule white 70%; the selected one white 100% with a canopy 2 pt stroke) at offsets OpenRouter (−150,−24), OpenAI (−55,14), Anthropic (55,−24), Gemini (150,14), Local (0,−56). Buddy thinking scale 1.8 at offset y 50.
  - share: CornerBrackets 220×84 plus buddy idle 1.5 at offset (102,34).
  - tryIt: white 85% card 200×120 radius 8 with shadow; a dashed canopy circle 40 (dash 4,3) at offset (40,10); "DRY RUN" (10 bold, tracking 1, canopy) at (−54,−42); buddy working 1.6 at (58,28).
  - sayHi: 2 rings (opacity 0.3/0.18, diameters 96/136) plus buddy listening 0.4 at scale 2.4. If `replied`, a bubble "Hi. I'm here when you need me." (bubble font, ink, pad v9 h12, capsule floating surface with regular material) at offset (150,−6).

### 2.3 Settings (`A/SettingsView.swift`), 700×520
- Sidebar (width 170) panes, each with an icon tile 20×20 radius 5 (fill colour 85%, white glyph 10 semibold):
  - "General" (gearshape.fill, gray)
  - "Voice" (mic.fill, canopy)
  - "Models" (cpu, sky)
  - "Safety" (shield.fill, hold)
  - "Shortcuts" (command, gray)
  - "Privacy" (lock.fill, landed)
  - "About" (info, gray)
- The detail shows the pane name at top (title 15 semibold ink, pad h20 t14), then a grouped form. Toggles use CanopySwitch; tint canopy.
- **General**: section "Behaviour":
  - "Input mode" → ModeSegments width 320.
  - Speed row: "Speed" … "Careful" [Slider 0…1 step 0.5, width 150] "Fast". Below: "Careful waits for the screen to settle after every step." (callout ink2). Binds `speed`. NOTE: speed is persisted but not used anywhere else in the app.
  - Toggle "Show the buddy" (`showBuddy`).
  - Toggle "Follow my cursor when idle" (`followCursor`).
  - Then the Safety section and the Brain section (same as below).
- **Safety section** (`:87-113`):
  - Toggle `confirmRisky`: "Ask before sending, deleting, paying or entering a password" with sub "Everything else runs without asking. Off: Freefall never asks."
  - Stepper `countdown` 1…10: "Countdown" … "{n} s" (mono ink2). NOTE: countdown is only displayed in the popover's waiting row; the confirm pill uses the brain's `countdown_s` (capped at 10).
  - Toggle `driveConsent`: "Allow Drive mode" with sub "Drive uses your real mouse and keyboard. Press Esc twice to stop."
  - LabeledContent "Stop" → "Esc twice, always on" (ink2).
  - Segmented picker "Pointer tolerance": "Sensitive" | "Standard" | "Assistive". Below: "{note} Used in Drive and Dry-run." Notes:
    - sensitive "The smallest pointer move stops a task."
    - standard "A short pointer move stops a task."
    - assistive "For gamepad, head and other assistive pointers: drift is ignored, a deliberate move still stops a task."
- **Brain section** (`:115-148`):
  - LabeledContent "Brain": status dot (connected "Connected" landed / connecting "Connecting" hold / unreachable "Not reachable" cutaway / off "Not connected" ink3; 6 pt dot plus caption ink2), TextField (mono, rounded border, width 230) bound to `brainURL`, and a "Retry" button if unreachable.
  - If brainNote: the note (callout ink2, selectable).
  - Toggle `autoStartBrain`: "Start the brain automatically" with sub "When nothing answers at a local brain URL, Freefall starts one with your model and keys."
  - LabeledContent "Provider and model": provider Picker (width 110; on change sets provider and default model, then `brainSettingsChanged()`) and a model TextField (mono, width 130; submit → `brainSettingsChanged()`).
- **Models** pane: the Brain section, then section "API keys":
  - Picker "Key" over `OPENROUTER_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY` (mono). Default selection `OPENAI_API_KEY`. Changing it resets the draft.
  - If saved and not replacing: LabeledContent "Saved in Keychain" with a "Replace" button. Else a SecureField "Paste the key" plus "Save" (disabled unless canSave; success → `brainSettingsChanged()`).
  - On failure: "Could not save to Keychain. Try again." (red).
  - Footer (callout ink2): "Keys stay in your login Keychain. Freefall hands the selected model's key (and the OpenAI key, for voice) only to the brain it starts on this Mac, as that process's environment: never over the network, never to files or logs. Saving a key or changing the model restarts that brain. A brain you start yourself, or a remote one, uses its own environment."
- **Safety** pane: the Safety section only.
- **Privacy** (`:201-230`):
  - Section "What leaves your Mac":
    - Picker "Share": "Whole screen" (screen) / "Private mode: one app" (app).
    - If app: Picker "App to share": "Pick an app" (tag "") plus `appChoices(privateApp)`. These are running GUI apps (not Freefall), deduplicated and sorted case-insensitively, with the saved app inserted first if it is not running.
    - `sendingText + "."` (callout ink2).
    - Then screen → "Every window on the display you are using streams to the model while Freefall runs, plus your voice and the text of the app you are using."; app → "Only that app's windows are sent; everything else is blacked out, and Freefall reads and acts in that app only."
  - Section "What the model sees": Toggle "Let the model see Freefall" (`letModelSeeFreefall`), then "Off: the buddy, pills and popover are hidden from screen capture."
  - Section "Permissions": rows "Screen Recording", "Accessibility", "Microphone". Each shows "checkmark.circle.fill" landed or "circle" ink3, plus an "Open" button → `PermissionsModel.open(pane)`.
- **Shortcuts**: section "Keys": "Push to talk" [Keycap "⌃Space"]; "Stop everything" [Keycap "Esc Esc"]; "Confirm / cancel" [Keycap "Return"][Keycap "Esc"].
- **Voice** (`:258-298`):
  - Section "Voice": "Microphone" → "System default"; "Format" → "24 kHz mono, 40 ms chunks" (mono); then "The microphone opens while you hold the talk keys, and stays open while Live is on."
  - Section "Spoken replies":
    - Toggle "Speak replies" (`voiceOn`).
    - Picker "Voice engine": "On this Mac" (system) / "OpenAI (cloud)" (openai). Disabled if voice is off. On change, voiceName = "".
    - Picker "Voice": "Default" (tag "") plus system voices "Name (lang)", or cloud voices capitalized (Alloy, Ash, Coral, Echo, Fable, Nova, Onyx, Sage, Shimmer). Disabled if off.
    - "Rate" … "Slow" [Slider 0…1, width 150] "Fast". Disabled if off.
    - Footer: system → "Spoken on this Mac: no key, nothing leaves your computer. The talk keys or Esc stop it at once."; openai with key → "Each reply's text goes to OpenAI with your OpenAI key and plays as it streams. The talk keys or Esc stop it at once."; openai without key → "Needs an OpenAI key (Settings > Models). Until then replies are spoken on this Mac."
- **About**: DropMark 36, "Freefall" (title), "Version 0.2.0. Open source, model-agnostic." (callout ink2). The version comes from `K/Protocol.swift:490`.

### 2.4 History (`A/HistoryView.swift`), 780×520
- Sidebar (width 230) is searchable with prompt "Search tasks". The filter is a case-insensitive title substring match.
- Groups "Today", "Yesterday", "Earlier" (empty groups hidden). Row height 34: StepGlyph (active → active; landed → done; else failed); title (body, 1 line); time (caption ink3, short time); spacer; formatDuration (mono ink3).
- Selection defaults to the first non-active visible task, else the first task (`:28-31, 53-55`). A selection hidden by search falls back the same way.
- Empty detail: "No tasks yet" or "No tasks match your search" (body ink2).
- Detail (ScrollView, padding 20, spacing 14, background `surface`):
  - Title (title font, ink).
  - Meta (caption ink2): "{Today|Yesterday|d MMM} {short time} · {Mode.capitalized} · {n} actions · {%.1f s}". If any wait time, append ", {%.1f} s of it waiting for you" (`:111-118`).
  - Notes joined by " " in a padded box (12, radius 10, sunken).
  - Legend: 6 swatches 8×8 radius 2 with labels "See","Send","Think","Act","App","Check", plus a Hatch swatch "Waited for you".
  - Action rows (padding v9, hairline dividers; `:139-180`):
    - Index (mono ink3, width 16); line (mono ink, 1 line) over words (caption ink3), column width 170.
    - Check / x mark 9 bold (canopy if ok, cutaway otherwise).
    - Stacked bar width 230, height 10, spacing 1. Segment width = value/scale*230 with min 1.5; scale = max(1, max totalMs over the steps). For segment 3 (Act) with waitedMs, the part `min(w, waited/scale*230)` is drawn as Hatch.
    - Under the bar, if waited: "waited %.1f s for you" (9.5 pt, hold).
    - Tooltip "See {ms} ms  Send …" (two spaces between entries).
    - Total "%.2f s" (monoStrong, width 58, trailing).
  - Clock colours: See ink3, Send ink3 50%, Think canopy, Act canopyHi 60%, App sky, Check sky 45%.
  - Hatch: fill hold 25%, then diagonal lines bottom-left → top-right every 4 pt, hold 1.6 pt.
  - Buttons (secondary): "Replay in Dry-run" → `mode=.dryRun; ask(title)`. "Copy log" → clipboard gets lines `"{line}\t{%.2f s}"` joined by "\n".

### 2.5 DisclosureView (`A/ShareView.swift:53-71`), 480×250, padding 28, `surface`
DropMark 28 plus "Before Freefall starts" (title ink), pad b14, then ShareConsent(accepted: done).

### 2.6 ShareConsent (`A/ShareView.swift:7-49`)
- `state.disclosureText` (body ink, wraps, selectable, pad b10).
- If captureMode == app: "App to share" (callout ink2) plus a Picker width 200 ("Pick an app" + running apps loaded once on appear), accessibility "App to share in Private mode". Then `sendingText` (callout ink2, pad b12).
- Else: "Private mode sends only the windows of one app you pick." (callout ink2, pad b12).
- Buttons: "I understand" (primary; disabled when mode is app and no app is picked) → `acceptDisclosure(); accepted()`. Link: screen → "Use Private mode instead"; app → "Share the whole screen". It toggles captureMode.

### 2.7 Overlay companion and pills: §4.

---

## 3. AppState (`A/AppState.swift`)

### 3.1 Persisted settings (UserDefaults; on Linux use a JSON/TOML config)
| key | type | default | side effect on set |
|---|---|---|---|
| mode | String InputMode ("dry-run","background","drive","guide") | "background" | changed while a session exists → close the session, session=nil, status=.off (`:42-51`). No auto-reconnect. |
| brainURL | String | "ws://127.0.0.1:8765/v1/session" | — |
| provider | String | "OpenAI" | — |
| model | String | "gpt-6-luna" | — |
| driveConsent | Bool | false | turned off while mode==drive → mode=background |
| confirmRisky | Bool | true | change → captureChanged (reconnect if a session exists) |
| countdown | Int | 3 | — |
| showBuddy | Bool | true | overlay.model.visible |
| followCursor | Bool | true | overlay.model.followPointer |
| speed | Double | 0.5 | — (unused) |
| seeFreefall (`letModelSeeFreefall`) | Bool | false | — (applied at openSession) |
| onboarded | Bool | false | — |
| captureMode | "screen"/"app" | "screen" | change → captureChanged |
| privateApp | String | "" | change while captureMode==app → captureChanged |
| disclosureAccepted | Bool | false | — |
| liveProvider | String | `LiveProviders.forApp(saved)`; default "gemini-live:gemini-4-live" (only vendors gemini-live, gemini, openai-realtime, realtime, openai are allowed; anything else → default) | — |
| autoStartBrain | Bool | true | — |
| voiceOn | Bool | true | speechChanged |
| voiceEngine | "system"/"openai" | "system" | speechChanged |
| voiceName | String | "" | speechChanged |
| voiceRate | Double | 0.5 | speechChanged |
| pointerTolerance | "sensitive"/"standard"/"assistive" | "standard" | change while a session exists → connect() |

History lives in `~/Library/Application Support/Freefall/history.json`: a JSON array of TaskRecord, newest first, capped at 200 on save, written atomically (`AppState.swift:555-568`).
- TaskRecord: `{id, title, state ("active|queued|done|stopped"), started: Date, ended?: Date, mode, notes:[String], steps:[Step]}`. Swift default Date encoding is seconds since 2001-01-01; Linux need not be compatible.
- Step: `{id(cmd_id), line, text, status("done|active|waiting|todo|failed"), ok, via, see?, send?, think?, act?, app?, check?, waitedMs?}`. `totalMs` is the sum of the six clocks.

Brain install record: `~/Library/Application Support/Freefall/brain.json` `{python?, root?}`. Brain log: `~/Library/Logs/Freefall/brain.log`. Linux suggestion: `$XDG_DATA_HOME/freefall/…` and `$XDG_STATE_HOME/freefall/brain.log`.

### 3.2 Published runtime state
- `status`: ConnectionStatus off | connecting | connected | unreachable(String). Default off.
- `label`: BuddyState, default idle.
- `tasks`: [TaskRecord].
- `draft` = "".
- `listening` = false.
- `live` = false.
- `liveDetail`: String?.
- `brainNote`: String?.
- `demo`: DemoState idle | running | done(planned:Int, said:String) | failed(String).
- `needsDisclosure` = false.
- Non-published:
  - `pendingText: [String]`, `forcedMode: InputMode?`, `session: ClientSession?`.
  - `mic: MicStreamer`, `audioSeq: UInt32`.
  - `confirmStarted: [cmd_id: Date]`. It is never written, so waitedMs is never populated in practice.
  - `demoSaid`, `demoTaskID`, `demoInstant`, `connectionAttempt: UUID`.
- Derived:
  - `current` = first task with state "active".
  - `recent` = first 3 non-active tasks.
  - `providerSpec` = `BrainLaunch.spec(provider, model)`.
  - `sharedApp` = privateApp, or nil if empty.
  - `isSharingNow` = `live || listening || label != .idle`.

### 3.3 Methods
- **recipients(includeLive)**: `Disclosure.recipients(provider, model, liveProvider: includeLive ? forApp(liveProvider) : nil, openAIKey: Keychain.has("OPENAI_API_KEY"))` (§5.9).
- **disclosureText**: `Disclosure.firstRun(recipients(includeLive:true))`.
- **sendingText**: `Disclosure.indicator(captureMode, sharedApp, recipients(includeLive: live), active: isSharingNow)`.
- **menuBarTitle**: `Disclosure.menuBarTitle(...)` with the same arguments.
- **effectiveMode**: `BrainLaunch.effectiveMode(requested: forcedMode ?? mode, provider, driveConsent)`. A scripted (Demo) provider gets guide if guide was requested, else dry-run. Drive without consent becomes background. Otherwise the requested mode.
- **keyAccountsForBrain**: `brainKeyAccounts(provider, forApp(liveProvider))`. The list is the provider's account, the live vendor's key, and "OPENAI_API_KEY", deduplicated. Live vendor map: gemini-live/gemini → GEMINI_API_KEY; openai-realtime/realtime/openai → OPENAI_API_KEY.
- **externalBrainNote**: "Using the brain already running at {brainURL}." If the provider has a key account and the key is saved, append " Your {Name} key is saved in Freefall, but this brain was started outside the app and uses its own environment ({ACCOUNT})."
- **missingKey**: if the provider has a key account and it is not saved, "{Name} needs a key. Paste it in Settings > Models."; else nil.
- **connect()** (`:241-284`):
  1. New attempt UUID; close and nil the session.
  2. `!disclosureAccepted` → status=.off, needsDisclosure=true, showDisclosure(), return.
  3. Invalid URL → why="Enter a valid ws:// or wss:// address in Settings > Brain."; status=.unreachable(why), brainNote=why, failPending(why), return. Valid means scheme ws/wss, non-empty host, no fragment, port 1–65535 if given (`K/BrainLaunch.swift:126-135`).
  4. status=.connecting.
  5. If `!autoStartBrain` or the URL is not local (host 127.0.0.1/localhost/::1): brainNote = brain.running ? nil : externalBrainNote; openSession; return.
  6. brainNote = brain.running ? nil : "Starting the brain". Then `brain.ensure(url, providerSpec, keys: Keychain.keys(for: accounts))`. The completion is ignored if the attempt is stale:
     - started → brainNote=nil, openSession.
     - alreadyRunning → brainNote = brain.running ? nil : externalBrainNote; openSession.
     - failed(why) → brainNote=why, status=.unreachable(why), failPending(why).
- **brainSettingsChanged()**: if our brain is not running, reconnect only if a session exists. Else stop the brain on a background queue, then connect().
- **failPending(why)**: clear pendingText. If demo running: demo=.failed(why), forcedMode=nil.
- **openSession(url)** (`:306-353`). Config:
  - mode=effectiveMode, driveConsent, captureMode.
  - targetApp = captureMode==app ? sharedApp : nil.
  - confirmations=confirmRisky.
  - captureEnabled=disclosureAccepted.
  - pointerTolerance.
  - capture.includeOwnWindows=letModelSeeFreefall; also `overlay.setVisibleToCapture(letModelSeeFreefall)`.
  - speakLive=true, speech=speechSettings, speechKey reads OPENAI_API_KEY lazily.

  Events (each guarded so it only applies if `self.session === s`):
  - connected → status=.connected; flush pendingText via sendText; if live, `startLive(forApp(liveProvider))`.
  - disconnected(why) → status=.unreachable(why); failPending; if live, endLive(notify:false).
  - liveState(l) → liveDetail = `l.error ?? "{provider after last ':'} · {Int(round(fps ?? 1))} fps"`. If `!l.on && live`, endLive(false).
  - say → demoSaid = text.
  - label → `label = BuddyState(label:)`.
  - task → taskUpdated. commandDone. clock. log → NSLog.

  Then status=.connecting, session=s, `s.start()`.
- **ask(text)**: trim; ignore if empty. If the session exists and status is connected, `sendText` (this also resumes after a stop). Else append to pendingText and connect() unless already connecting. Then clear draft.
- **runDemo()**:
  - If missingKey: demo=.failed(missingKey + " Or go back and pick the Demo model."), return.
  - demo=.running, demoInstant=false, demoSaid="", demoTaskID=nil, forcedMode=.dryRun.
  - pendingText = ["Find the most obvious button on screen and say what it does. Dry run: do not change anything."]
  - connect().
- **runInstantDemo()**: same but no key check, demoInstant=true, pendingText=["scroll down"] (`instantDemoText`).
- **demoProgress(t)** (called from taskUpdated):
  - Only while running. The first task id seen becomes demoTaskID.
  - On that task's done/stopped: done → `.done(planned: steps.count of that task, said: demoSaid)`; stopped → `.failed(t.notes.last ?? "The dry run stopped before it finished.")`.
  - Then forcedMode=nil and connect() (reconnect in the user's mode).
- **stop()**: clear pendingText; `session?.userStop()`.
- **setLive(on)** (`:426-445`):
  - No-op if unchanged. Off → endLive(notify:true).
  - On:
    - Needs disclosure, else show it.
    - Stop push-to-talk if listening.
    - mic.onLevel → `overlay.setMicLevel`.
    - mic.onChunk → if live, `audioSeq+=1; sendAudio(chunk, seq)`.
    - Start the mic. On failure, overlay error "Microphone unavailable" and return.
    - live=true, liveDetail="Starting".
    - If connected, `startLive(provider)`; else if not connecting, connect() (the connected handler starts live).
    - overlay state listening.
- **endLive(notify)**: live=false, liveDetail=nil, mic.stop, notify → `stopLive()`, mic level 0, overlay idle.
- **startListening()** (hotkey down; `:458-477`):
  - Always first `session?.stopSpeaking()`.
  - Ignore if already listening or live. Needs disclosure.
  - If there is no session or it is not connected, connect().
  - `session?.resumeInput()`.
  - mic callbacks as above (no live check). `mic.start()` → listening=true, overlay listening. On failure, "Microphone unavailable".
- **stopListening()** (hotkey up): only if listening and not live. mic.stop (flushes the tail chunk), listening=false, `session?.endAudio()`, overlay thinking.
- **taskUpdated(t)**:
  - Existing task: update state/title/notes; on done/stopped set ended if unset.
  - New: insert at index 0 a TaskRecord(id, title, state, started=now, mode=effectiveMode.raw, notes).
  - Save history; demoProgress.
- **commandDone(cmd, out)**: append or replace a Step on the *first active task*. id=cmd_id, line, text=`Step.words(line)`, status done/failed by ok, ok, via, waitedMs. It does not save; saving happens on clock/task events.
- **clock(c)**: find the step by cmd_id in any task and set see=obs, send=net, think=inf, act=disp, app=app, check=fb (the `line` field is ignored). Save.
- **Step.words(line)** (`:525-553`), via `CommandParser.parse`; unparsable → line:

  | command | words |
  |---|---|
  | type t | "Typed \"t\"" |
  | click | "Clicked" |
  | double | "Double-clicked" |
  | press keys | "Pressed a+b" |
  | scroll | "Scrolled" |
  | drag | "Dragged" |
  | move | "Moved" |
  | wait ms | "Waited {ms} ms" |
  | say t | "Said \"t\"" |
  | done t | t, or "Done" if empty |
  | inspect | "Looked closer" |
  | press #N | "Pressed" |
  | type #N t | "Typed \"t\"" |
  | focus | "Focused" |
  | open n | "Opened {n}" |
  | point / point #N | label empty → "Pointed"; else "Pointed at \"{label}\"" |
  | circle | "Circled" |
  | arrow | "Drew an arrow" |
  | highlight | "Highlighted" |
  | clear | "Cleared the drawings" |
  | anything else | line |
- **acceptDisclosure()**: `wanted = needsDisclosure`; disclosureAccepted=true; needsDisclosure=false. If wanted, pending text exists, or demo is running → connect().
- **captureChanged(changed)**: if changed and a session exists → connect().
- **speechChanged()**: `session?.setSpeech(speechSettings, key: read OPENAI_API_KEY)`.
- **shareableApps()**: names of running regular apps (not Freefall), deduplicated, sorted case-insensitively. Linux: X11 `_NET_CLIENT_LIST` WM_CLASS, or the AT-SPI desktop application names.
- **PermissionsModel** (`:570-609`): screen = CGPreflightScreenCaptureAccess, accessibility = AXIsProcessTrusted, microphone = authorized. `poll()` refreshes every 1 s. `open(pane)` asks once (mic requestAccess; screen CGRequestScreenCaptureAccess; AX prompt), then opens System Settings `x-apple.systempreferences:com.apple.preference.security?{Privacy_Microphone|Privacy_ScreenCapture|Privacy_Accessibility}`. Linux mapping:
  - screen → portal ScreenCast consent (Wayland) or always OK (X11).
  - accessibility → AT-SPI enabled (`org.a11y.Status IsEnabled`) plus XTest/RemoteDesktop.
  - mic → PipeWire/Pulse availability.

### 3.4 Disclosure wording (`K/Disclosure.swift`)
- **company(vendor)**: openrouter → "OpenRouter"; openai, openai-realtime, realtime → "OpenAI"; anthropic → "Anthropic"; gemini, gemini-live, gemini-computer-use → "Google"; dashscope, qwen, qwen-omni → "Alibaba Cloud"; anything else (ollama, fake) → nil.
- **modelCompany(model)**: only if the model contains "/". Prefix: google → Google; openai; anthropic; meta-llama, meta → Meta; mistralai, mistral → Mistral; qwen → Alibaba Cloud; x-ai, xai → xAI; deepseek → DeepSeek; moonshotai → Moonshot AI; z-ai → Zhipu AI; amazon; microsoft; cohere.
- **plannerName**: company, or "{company} ({routed} model)" when the routed company differs.
- **recipients**: planner name, then the live vendor's company, then "OpenAI" if the OpenAI key is saved. Deduplicated, in order.
- **list**: "A"; "A and B"; "A, B and C".
- **firstRun**: no recipients → "Freefall reads your screen, your voice and the text of the app you are using on this Mac only, while it is running."; else "Freefall sends your screen, your voice and the text of the app you are using to {list}, while it is running."
- **privateModeHint** = "Private mode sends only the windows of one app you pick."
- **menuBarTitle**:
  - capture app and no app → "Private: no app picked".
  - no recipients → "Stays on this Mac".
  - not active → "Shared with {list} when you ask".
  - else "{Screen|AppName} → {recipients joined ", "}".
- **indicator**:
  - screen:
    - none → "Your screen, voice and app text stay on this Mac"
    - active → "Sending your screen, voice and app text to {list}"
    - idle → "Shared with {list} when you ask: your screen, voice and app text"
  - app:
    - no app → "Private mode: pick an app to share in Settings"
    - none → "Private: only {app}, and it stays on this Mac"
    - active → "Private: sending only {app} to {list}"
    - idle → "Private: {app} only, shared with {list} when you ask"

---

## 4. Theme and companion

### 4.1 Tokens (`C/UI/Theme.swift`)
Colours, light / dark (sRGB hex; alpha in parentheses):

| token | light | dark |
|---|---|---|
| canopy | #FF6233 | #FF7246 |
| canopyHi | #FF8F61 | #FF9C73 |
| canopyDeep | #E34A1C | #F0582B |
| canopySoft | #FF6233 (0.12) | #FF7246 (0.16) |
| sky | #5E9BFF | #7EAFFF |
| hold | #F2A600 | #FFBB2E |
| holdDeep | #D48A00 | #E8A010 |
| cutaway | #E3365A | #FF5577 |
| landed | #1FA971 | #38C98B |
| ink | #15171C | #F3F4F7 |
| ink2 | #5A606C | #A4A9B5 |
| ink3 | #8C919C | #6D7380 |
| hairline | #15171C (0.10) | #FFFFFF (0.09) |
| hairlineStrong | #15171C (0.16) | #FFFFFF (0.16) |
| surface | #FFFFFF | #1D1F26 |
| surfaceSunken | #F2F3F5 | #15171C |
| materialTint | #FFFFFF (0.72) | #1E2028 (0.78) |
| stratos | #0E1222 (both) | |

- Altitude gradient (onboarding art and demo stage), top → bottom: #8DB3EC, #C9D3EA, #F6C9A8, #F4A27C.
- Body gradient, top-leading → bottom-trailing:
  - default: [canopyHi, canopy, canopyDeep]
  - waiting/paused: [hold@0.85, hold, holdDeep]
  - error: [cutaway@0.85, cutaway, cutaway]
- Typography (SF system; on Linux use Inter/Cantarell plus a monospace):
  - display 26 semibold; title 15 semibold; headline 13 semibold; body 13 regular; bubble 13.5 medium; label 12 semibold; callout 12 regular; caption 11 medium; mono 11; monoStrong 11 semibold mono.
- Radius: bubble 14, popover 14, window 12, card 10, field 8, button 7, segment 7, keycap 8.
- Space: 4, 6, 8, 12, 16, 20, 24, 32; popoverPadding 14.
- Motion springs (response, damping): snappy (0.28, 0.82), buddy (0.42, 0.72), soft (0.55, 0.90), pop (0.32, 0.60). Reduce Motion → easeOut 0.2 s.
- Durations: micro 0.12, fast 0.18, base 0.24, slow 0.40.
- Buddy constants:
  - size 28; tip (3,3); tipToCenter (13,13); restOffset (24,20); breathPeriod 3.6.
  - `flightDuration(d)=clamp(d/900, 0.55, 1.2)`; `arcLift(d)=min(0.22d, 110)`.
  - trailSamples 12, trailStep 0.022; maxTilt 40; pillGap 22.
- **FloatingSurface** (pills and bubble): fill material plus materialTint. Solid `surface` instead when Reduce Transparency, Increase Contrast, or env `FREEFALL_SOLID=1`. Stroke hairline 0.5 (increase contrast: ink 35%, 1 pt). Shadows black 16% r9 y6 plus black 10% r1 y1. In egui, draw solid materialTint over surface at ~0.9 alpha plus the shadows.

### 4.2 BuddyState (`Theme.swift:113-148`)
States: idle, listening, thinking, working, waiting, paused, error, done.
- From protocol label: "Listening", "Thinking", "Working", "Paused", "Waiting for you"; anything else → idle.
- word: "" / "Listening" / "Thinking" / "Working" / "Waiting for you" / "Paused" / "Error" / "Done".
- dot colour: waiting and paused → hold; error → cutaway; done → landed; others → canopy.

### 4.3 BuddyModel (`C/UI/BuddyModel.swift`), stepped at 60 Hz
- **Published state**: state, labelText, pose{tip, tilt°, scale, breath 0–1, trail, shake, time}, bubble, confirm, micLevel, ink[], visible, burstStart, ripple. Also followPointer, pillRect, onStop, onConfirm, holdUntil.
- **Initial tip**: pointer + restOffset.
- **setLabel(label, detail)**: state = BuddyState(label). Text: working → `(detail ?? label).prefix(28)`; idle → ""; else the label.
- **set(state, text)**:
  - labelText = text ?? word.
  - On a state change, record the time and announce "Freefall is {labelText or "idle"}" (throttled to one per 1.5 s).
  - errorStart for error; burstStart for done; stateReset = now+4 s for error/done (then back to idle with "").
  - Leaving waiting with a pending confirm sends `onConfirm(id, false)` once and clears it.
- **showError(t)**: error state with text `t.prefix(40)`.
- **say(t)** / **transcript(t)** set the bubble.
- **requestConfirm(id, summary, countdown)**: confirm total=max(1, countdown). State waiting, text "Waiting for you". High-priority announcement "Freefall wants to {summary lowercased} in {Int(countdown)} seconds".
- **answerConfirm(ok)**: clear the confirm, `onConfirm(id, ok)`, state working if ok, else idle.
- **hoverConfirm(inside)** pauses the countdown while hovered (accumulated `pausedFor`). remaining = `max(0, total − (t − start − paused))`. At 0 the answer is no.
- **draw(ink)**: keep the last 24. **clearInk()** removes all ink and clears holdUntil.
- **point(to, hold=6 s)**: fly, then `holdUntil = now + hold + flight.duration`.
- **fly(to, then)**: clears holdUntil. Reduce motion: teleport, callback at +0.15 s. Else `Flight.plan` from the current tip; the callback fires 0.05 s after landing (the click happens there).
- **advance(pointer, t)**, with dt clamped to 0.05:
  - mic level smoothing: tau 0.04 when rising, 0.18 when falling; `lv += (raw−lv)(1−e^(−dt/tau))`.
  - In flight: pose from the Flight. When finished: clear the trail, tilt 0, scale 1, ripple at the end point.
  - Else if followPointer, state not working/waiting, and not holding: spring to pointer+(24,20) with k=120, damp = 2√k·0.72; semi-implicit Euler.
  - Run due landing callbacks.
  - breath (not reduce motion, not flying, more than 2 s since the state change): `(1−cos(2π(t−last−2)/3.6))/2`.
  - Error shake for 0.4 s: `6·sin((t−e)/0.4·3·2π)·(1−(t−e)/0.4)`.
  - Expiry: stateReset; bubble expiry; confirm timeout → no; ink `until<t` removed; hold expiry (also zeroes velocity); ripple after 0.6 s; burst after 0.7 s.
- **Bubble timing**:
  - say style: types on at `per = min(0.022, 0.9/len)` s per character. Fully opaque until `fadeStart = start + min(0.9, 0.022·len) + 3 + 0.04·words`, then fades over 0.4 s with a −4 pt y offset, then expires.
  - transcript style: shown in full, never expires (replaced by the next bubble).

### 4.4 Drawing the companion (`C/UI/BuddyViews.swift`, `Overlay.swift`)
- **DropShape**, in a 28 box: tip (3,3) → (18.43,7.34) → arc centre (16,16) r9 the long way round to the second tangent point (7.34,18.43) → close. It is a teardrop pointing up-left; the tip is the hotspot.
- **BuddyView**, 28×28, layers bottom → top:
  - Listening:
    - ring 22 diameter, canopy 1.6, scale 1+lv·0.9, opacity 0.55 (reduce motion: scale 1.3, opacity 0.2+lv·0.5);
    - ring 22, canopy 1.2, scale 1.3+lv·1.3, opacity 0.22 (not drawn with reduce motion).
  - Done burst (b<0.6 s): landed ring 22, stroke 2, scale 0.6+1.6·(b/0.6), opacity 0.5·(1−b/0.6).
  - Body: the idle gradient and the state gradient stacked, crossfaded over 0.18 s (canopy states: idle, listening, thinking, working, done).
  - Thinking: a shimmer band 14×48, horizontal gradient [clear, white 0.8, sky 0.5, clear], rotated 25°, x offset −24+48·phase (phase = (t mod 1.1)/1.1), masked to the drop.
  - Highlight: white 35% ellipse 9×6 rotated −45°, centred at (12.5,12.5).
  - Increase contrast: ink 60% stroke 2.6.
  - Outline: white 95% stroke 1.6.
  - Glyph at (16,16), white: paused/waiting two bars 2.2×7 r0.8 gap 2.2; error "!" 10 heavy; done checkmark 7.5 heavy.
  - Shadow (colour, radius, y):
    - waiting/paused: hold 45%, 7, 4
    - error: cutaway 40%, 6, 4
    - working: canopy 55%, 10, 6
    - others: canopy 40%, 6, 4
  - Breath: scale 1+0.035·breath around (16,16), y −1.5·breath.
- **Overlay**:
  - One transparent, click-through panel per screen at screen-saver level, on all workspaces. Linux X11: override-redirect ARGB window with an empty input shape; Wayland: wlr-layer-shell overlay layer or a transparent always-on-top egui viewport with mouse passthrough.
  - Mouse input is enabled only while the pointer is over the pill rect inset by −2 (`Overlay.swift:265-277`).
  - Excluded from capture unless "Let the model see Freefall" (sharingType none / readOnly). Linux: exclude its window ids from capture.
  - Rebuilt on screen changes.
  - Placement:
    - Body box top-left = tip−(3,3), positioned at tip−3+14 + shake (x only).
    - Scale and tilt about (16,16).
    - Drawn only if visible and the tip is within the screen rect grown by 60.
  - Layer order: ink → trail → ripple → buddy → bubble → pill.
  - **Trail**: `Flight.trail`: 12 samples, 22 ms apart, diameter 7−6k, alpha 0.45(1−k), canopy, newest first.
  - **Ripple**: circle 26, canopy stroke 2, scale 0.4+1.2k, opacity 0.7(1−k), k = (t−t0)/0.6.
  - **Bubble**:
    - Frame w=264, h=140, vertically centred on the body centre.
    - Flip when `center.x+24+240 > screen width`.
    - Not flipped: x = center.x+16+w/2, tail on the left, aligned leading. Flipped: x = center.x−16−w/2, tail on the right, aligned trailing.
    - Text max width 216, 4 lines, padding v9, h12 (+8 on the tail side), bubble font. Ink for say; ink2 plus a blinking canopy caret 1.5×15 (0.5 s on / 0.5 s off) for transcript.
    - BubbleShape: rounded rect radius min(14, h/2), 8 pt tail made of two quad curves at mid-height.
    - Regular material.
  - **Pill**: centred at (center.x, center.y + 22 + 15). It is the ConfirmPill if a confirm is pending, else the LabelPill if state != idle and labelText is not empty.
  - **LabelPill**:
    - h26, pad leading 10, trailing 4, spacing 7.
    - Dot 6 in `state.dot` (listening: opacity 0.55+0.45·cos(2πt/1.2)).
    - Text: label font, ink. Thinking: a sky shimmer sweeps across the text (gradient stops phase±0.25, period 1.1 s).
    - Stop button 18 (ink 10% circle plus a 7×7 ink square r1.5) → onStop → `session.userStop()`.
    - Capsule, ultra-thin material.
  - **ConfirmPill**:
    - h34, pad 6/6, spacing 8.
    - Ring 22: track stroke 2.2 ink 12% (hover: hold 20%); progress trim remaining/total, hold colour, round cap, starting at 12 o'clock; centred number `ceil(remaining)` in monoStrong.
    - Summary (label font, 1 line); "in {secs} s" (callout ink2, monospaced digits); divider 0.5×18 hairlineStrong.
    - "Cancel" button (ink text, filled capsule ink 7% / 14% pressed, h22, pad 9; key Esc).
    - "Now" button (canopy text, no fill; key Return).
    - The overlay panel can become key so Return/Esc work.
  - **Ink layer** (`Overlay.swift:117-184`): opacity = clamp((until−t)/fade, 0, 1) with fade 0.8. Shapes are clipped to `clip` rects (except labels).
    - circle: stroke ellipse 3 pt.
    - highlight: rect inset −3, radius 6, fill colour 14%, stroke 2.5.
    - arrow: line width 3, round cap, from the start to 0.6·14 short of the tip; filled head length 14 at ±π/7.
    - label: white headline text measured within 280×60, box w+20 × h+10, capsule filled with the colour. Placed 10 below the target, or above it when it does not fit; x clamped to 8 from the screen edges.
    - text: headline in the colour, centred.
    - other (rect, inspect): dashed [6,4] width 2, radius 6.
    - The colour is always canopy (ink.draw's `color` field is ignored).

### 4.5 Flight (`C/UI/Flight.swift`)
- Quadratic Bézier S → C → T. C = midpoint + n·arcLift(d), where n is the unit normal of S→T that points up the screen (negative y; when y is 0, the one with negative x).
- Duration `clamp(d/900, .55, 1.2)`. Progress u is linear and clamped; e = easeInOutCubic(u) (`u<.5 ? 4u³ : 1−(−2u+2)³/2`). Position = B(e).
- Tilt: angle = atan2(tangent)·180/π + 135, normalized to ±180; `tilt = clamp(angle·sin(πu), ±40)`. Scale = 1+0.12·sin(πu).

### 4.6 DemoStage / BuddySheet (`C/UI/DemoStage.swift`)
- **DemoStageView**: Altitude background. A light card 360×190 (radius 12 white, shadow black 18% r20 y12, pad 16, offset (−60,−20)) containing:
  - traffic lights #FF5F57, #FEBC2E, #28C840 (11 pt);
  - "Directory" (title, #15171C);
  - a search field 220×26 radius 7 white, showing "Search" in grey or the query in #15171C, border black 12% 0.5 or black 35% 1.5 when filled;
  - a "Search" button (headline, #15171C on #F2F3F5, h26, pad 10, border black 12%);
  - the result text (mono #5A606C, default "No search yet").
- **BuddySheetView**: 7 cards 150 wide, spacing 12, padding 16, sunken background. Each card has a 120-tall sunken top with BuddyView at scale 1.6 (micLevel 0.45+0.35·sin(5t)) and its LabelPill (idle: empty), then the title (headline) and a subtitle (callout ink2):

  | state | title | subtitle |
  |---|---|---|
  | idle | "Idle" | "Follows your cursor" |
  | listening | "Listening" | "Rings follow your voice" |
  | thinking | "Thinking" | "A light shimmer" |
  | working | "Working" | "Flies, leaves a trail" |
  | paused | "Paused" | "Amber and still" |
  | error (pill "Can't find Search") | "Error" | "One shake, plain words" |
  | done | "Done" | "Landed, verified" |

- **OverlayDemo** (`app/Sources/freefall-client/OverlayDemo.swift`): scripted state sequences used for screenshots (listening transcript "search for Je"; working detail "Typing in Search"; confirm "Press Search"; done say "Found Jev. One result."). The full sequence is at `:91-104`.

---

## 5. Client logic

### 5.1 Brain launch (`K/BrainLaunch.swift`, `C/BrainProcess.swift`)
- **Providers** (name, vendor, key account, default model):
  - OpenRouter / openrouter / OPENROUTER_API_KEY / "google/gemini-3.1-flash-lite"
  - OpenAI / openai / OPENAI_API_KEY / "gpt-6-luna"
  - Anthropic / anthropic / ANTHROPIC_API_KEY / "claude-haiku-5-5"
  - Gemini / gemini / GEMINI_API_KEY / "gemini-3.1-flash-lite"
  - Local / ollama / none / "qwen2.5vl:7b"
  - Demo / fake / none / "demo" (scripted)
  - Unknown names fall back to OpenRouter (`provider(named:)` is case-insensitive).
- **spec** = "{vendor}:{trimmed model or default}".
- **localEndpoint**: host 127.0.0.1, localhost or ::1; port from the URL, default 8765. localhost maps to 127.0.0.1. The TCP probe connects to 127.0.0.1 for ::1. There is no other port selection: the port comes from the URL.
- **Command**: `serve = ["-m","freefall.cli","serve","--host",H,"--port",P,"--provider",SPEC]`.
  1. Candidate roots: install.root and `rootNextTo(bundle)` (bundle/../../..), kept only if `root/pyproject.toml` exists.
  2. First existing of install.python, then `root/.venv/bin/python` → `python serve…`.
  3. Else the first existing uv of `~/.local/bin/uv`, `/opt/homebrew/bin/uv`, `/usr/local/bin/uv`, `~/.cargo/bin/uv` → `uv run --quiet --project ROOT python serve…`.
  4. Else fail with "Freefall could not find its brain. In the Freefall folder, run: make app".
- **Child environment**: inherits the app environment, plus the non-empty keys, plus:
  - `FREEFALL_APP_KEYS` = comma-joined sorted key names
  - `FREEFALL_EXIT_WITH_APP=1`
  - `PYTHONUNBUFFERED=1`
- **Logging and stdin**: stdout/stderr go to the log, which is recreated with mode 0600 on each start. Stdin is a pipe the app holds; the brain exits when it closes.
- **ensure()** (`BrainProcess.swift:77-98`, on a serial queue):
  - Non-local URL → `.alreadyRunning`.
  - If our child is running: read the keys; if the spec or the key fingerprint changed, stop it.
  - If the port is listening → `.started` if the child is ours, else `.alreadyRunning`.
  - Else start: poll the port every 0.2 s for up to 25 s; done when it listens, fail early if the process exits.
  - On failure: redact the last 4000 bytes of the log, stop, and return `failed(explain(tail))`.
- **redact**: replaces each secret of ≥8 chars, plus these patterns:
  - `\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=\-]{6,}`
  - `\bsk-[A-Za-z0-9_\-]{8,}`
  - `\bAIza[0-9A-Za-z_\-]{30,}`
  - `([?&](?:key|api[_-]?key|access[_-]?token|token)=)[^&\s"']+`
- **explain** (plain words):
  - "No module named" / "ModuleNotFoundError" → "The brain's Python setup is incomplete. In the Freefall folder, run: make app"
  - "already in use" / "Errno 48" → "Port {port} is taken by another program. Quit it, or change the brain URL in Settings." (on Linux the errno is 98)
  - "must be private" → "The folder ~/.freefall is shared with other users. Run: chmod 700 ~/.freefall"
  - "requires a different Python" / "SyntaxError" → "The brain needs Python 3.11 or newer. Run: make app"
  - otherwise the last non-empty log line → "The brain stopped: {first 160 chars}"
  - empty log → "The brain did not start. See ~/Library/Logs/Freefall/brain.log"
- **stop**: SIGTERM, wait up to 3 s, SIGKILL, close stdin.

### 5.2 Keychain (`C/KeychainWrite.swift`)
- Generic password, service "ai.freefall.app" (override with env `FREEFALL_KEYCHAIN_SERVICE`), account = env var name, accessible when unlocked.
- save: update, or insert if missing. read: only to hand to our brain or the cloud voice. has, delete. `keys(for:)` skips missing and empty values.
- KeychainDraft (`C/KeychainDraft.swift`): `value`, `replacing`, `saveFailed`. `canSave` = trimmed value is non-empty. `save` trims, persists, and resets on success; on failure it sets saveFailed and keeps the value.
- Linux: Secret Service (zbus) with attributes {service: "ai.freefall.app", account}.

### 5.3 Connection (`C/BrainConnection.swift`)
- One WebSocket, max message 16 MiB. Text frames are JSON envelopes; binary frames are media.
- On open → `opened()`. Receive loop: decode the envelope or media; unknown payloads are dropped silently.
- Send errors or close → `onClose("send failed: …" | "closed ({code}): reason" | error text)`, reported once.
- Envelope (`K/Protocol.swift:40-71`): `{type, id:"evt_"+20 lowercase hex, session?, ts, data}`, encoded with sorted keys and unescaped slashes.
- Media: 13-byte big-endian header `[u8 kind][f64 ts][u32 seq]` + payload. Kinds: 1 JPEG frame, 2 PCM16 24 kHz mono mic, 3 PCM16 voice out.
- `ts` comes from the session clock: monotonic seconds from session start.

### 5.4 ClientSession (`C/ClientSession.swift`)
- **SessionConfig defaults** (`:5-43`):
  - mode background, driveConsent false, captureMode screen, confirmations true, captureEnabled true.
  - autoConfirm nil, staleMs 1500, flyBeforeActing true.
  - interruptOnUserInput nil: by mode, true unless background or guide (`:31`).
  - pointerTolerance standard. Effective tolerance: background always uses standard.
  - speakLive false (the app sets true), speech nil.
  - capture: maxFPS 4, maxEdge 1280, jpegQuality 0.7, heartbeat 1 s, cropToTarget true, targetWait 5 (`Capture.swift:32-57`).
- **start()** (`:152-192`):
  - Warm up the keyboard layout. Wire the connection: onMedia plays kind=voice via VoicePlayer if speakLive and not stopped. onClose → `events.disconnected(why)` then `close()`.
  - Create the UserInputTap with the tolerance:
    - `agentBusy` = interrupts && (busy || held keys not empty).
    - onDecision → `userInput(d)`.
    - onEscape → `escapePressed()` (stop speech, clear ink).
  - If the tap fails: drive mode → `disconnected("Drive requires Input Monitoring")` and return; else log "input tap unavailable; user takeover detection is off".
  - Connect. overlay.onStop → userStop. overlay.onConfirm → send `confirm.reply {confirm_id, approved}`.
  - Install a crash release: atexit and SIGINT/TERM/HUP release held keys and buttons.
- **opened()** sends session.create:
  ```json
  {"client":"Freefall.app/0.2","displays":[{"id":1,"width_pt":1512,"height_pt":982,"scale":2,"origin":[0,0]}],
   "modes": mode=="dry-run" ? ["dry-run"] : ["dry-run", mode], "mode": mode,
   "input_backend": executor.inputBackend,   // "none" for dry-run/guide
   "target_app": targetApp (omitted when nil), "capture":"screen"|"app",
   "confirmations": false (omitted when true),
   "capabilities":["ax.query","ax.elements","live","voice.out"],
   "drive_consent": driveConsent  /* always present */}
  ```
  Then start capture (if captureEnabled) and a 0.5 s timer → `publishState()`.
- **publishState** (`:424-443`):
  - Skipped while busy.
  - `client.state {held:[names], frontmost_app, pointer:{x,y} rounded, drive_consent}`.
  - In Private mode, frontmost_app is the target's name only when the frontmost pid is the target pid, else null. On the whole screen it is the frontmost app's name.
  - Sent only when it changed, compared with the pointer coarsened to 50 pt.
- **Capture** (`Capture.swift`, ScreenCaptureKit):
  - The display under the pointer, ≤4 fps, long edge ≤1280 px, JPEG q 0.7.
  - FrameGate (`C/FrameGate.swift`):
    - Luma grid of 256×160 samples at cell centres, `(B*29+G*150+R*77)>>8`.
    - A frame counts as changed when any sample differs by more than 6. The changed rect is in frame pixels; the baseline updates only on a change.
    - Frames are sent when changed, or as a heartbeat every 1 s with `changed_rect: []`. The first frame reports the full rect.
  - Private mode: masked to the target's windows, cropped to their bounding box +8 pt; `region` and `windows` are set in the meta. Capture is bound to the process instance (pid + start time). On app launch or Space change it retries after 0.5 s.
  - Per frame: binary JPEG, then `media.frame.meta {seq,width,height,display,scale,changed_rect,region?,windows?}`. Record FrameHistory (64 entries) and keep the last 64 mappings.
  - Then, only with a target app, refresh the element table: one read at a time, the newest frame waiting goes next. Send `ax.elements {table, frame_seq, frame:[w,h], elements, truncated?}`, or `{…, unchanged:true}` when the same as the last table.
- **Incoming** (`:447-512`):
  - session.created → store the session id; events.connected.
  - computer.label.updated:
    - if the label is "Paused" or "Listening", `halt(nack:nil)` (drop the queue silently);
    - `overlay.setLabel(label, detail)`;
    - events.label.
  - computer.commands → append the cmds (fill a missing `frame_seq` from the event-level `frame_seq`), then pump.
  - computer.safety.started/finished → events.safety. If outcome == "block", overlay error `reason.prefix(40)` or "Blocked for safety".
  - confirm.request:
    - overlay present → `requestConfirm(id, summary, min(countdown_s, 10))`;
    - no overlay → reply `approved = autoConfirm ?? false`.
  - ink.draw: needs overlay and the latest mapping. Params x, y; w (or r·2, default 40); h (default w). Converted to global points. ttl_ms default 1200; text from params.text; clip = inkClip.
  - say → bubble; speaker.speak if no live session is active and not stopped; events.say.
  - task.updated → if state done and the overlay is not in error, overlay done; events.task. task_id may be an int; notes may be a string or an array.
  - ax.query → answer from the target, or the frontmost app when there is no target: `ax.result {query_id, app, elements, windows, frame}`.
  - live.state:
    - live = l if on, else nil;
    - when off, flush the voice;
    - overlay listening/idle;
    - if error, overlay error;
    - events.liveState.
  - live.transcript: role user → transcript bubble; agent → say bubble (not spoken).
  - live.activity:
    - interrupted → voice flush (barge-in);
    - user active and not busy → overlay listening.
  - clock.report → events.clock.
  - error → overlay showError(message); events.error.
- **pump()** (`:615-677`), one command at a time:
  1. Backend selection: stopped → refuse with "mode_unavailable". cmd.mode == "dry-run" → the simulation executor. cmd.mode must equal the session mode, and drive needs consent; otherwise "mode_unavailable".
  2. Mapping = frames[cmd.frame_seq] ?? latest.
  3. Parse with the frame size. Failure → "bad_command: {reason|unparsed}".
  4. Element commands → runElement. The table and n must match the wire `element` ref; a missing table/entry → "stale_target". Fly to the element centre first unless it is a show command.
  5. Pointer commands: `FrameHistory.isStale(seq, now, point, radius 48)` → "stale_target". Stale means the frame is older than 1500 ms and a later frame's changed_rect touches the point ±48; a nil rect counts as a change, an empty rect is a heartbeat.
  6. `wait ms`: asynchronous timer, then ok via "noop". It never blocks Stop.
  7. Show commands (point/circle/arrow/highlight/clear): execute (mode check), and if ok call `show()`. The ack does not wait for the flight.
  8. Otherwise, with an overlay and a point: fly the Drop to the global target and run the executor on landing; else run immediately.
  9. A generation ticket invalidates callbacks after a halt.
- **finish**:
  - Send `computer.command.results {results:[{cmd_id, ok, at, error?, observed?}]}`. In dry-run, observed gets `planned` (first 12 described events).
  - A local note is never sent: it is logged and shown as an overlay error, or as "Blocked by another app" if the overlay is visible to capture.
  - events.commandDone; pump the next command.
- **show()** (Guide marks; `:558-610`):
  - point X Y: fly with a 6 s hold. Non-empty label → a "label" ink at the rect. If the rect is larger than 2×2 (an element), also a "highlight" ink, clipped.
  - circle: radius scaled `r·display.widthPt/shotW`.
  - arrow: from a to b.
  - highlight: x,y to x+w−1, y+h−1.
  - clear: clearInk.
  - All are canopy, last 6 s, fade out over 0.8 s.
  - events.guide(mark), with kind point|circle|arrow|highlight|clear.
- **Stop paths**:
  - userInput: ignore; interrupt → `halt(.userInput)`; killAll → `halt(.escape)`, stopped=true, overlay paused with text "Stopped".
  - userStop (pill Stop or popover Stop): stopped=true; `halt(.escape)`.
  - halt(scope):
    - collect the in-flight and queued ids, clear the queue;
    - escape → flush the voice plus escapePressed;
    - new generation; release all held input (both executors).
    - If a scope is given and there were ids, or the scope is escape, or keys were released: send `computer.input.nack {scope, cmd_ids, released}`.
  - resumeInput: stopped=false; reset the kill switch. It is called by sendText, startListening and startLive.
- **Other outgoing**:
  - `sendText` → `input.text.append {text}`.
  - `sendAudio` → media kind 2.
  - `endAudio` → `input.audio.end {pointer:{x,y}}`, with the pointer rounded (this makes a spoken "click" land at the pointer).
  - `taskAction(type, id)` → `{task_id}` (unused by the app UI).
  - `startLive(provider)` → `live.start {provider}`.
  - `stopLive` → `live.stop {}` plus voice flush.

### 5.5 Input arbitration, Esc twice, takeover (`K/Safety.swift`, `C/InputTap.swift`)
- Listen-only global tap. Events Freefall posts carry the user-data tag `0x05C7D1FE` and are ignored.
- Every user Esc key-down (macOS keycode 53) calls `onEscape` (stop speaking, clear ink).
- Arbiter:
  - Esc: records the time; a second Esc within 1.0 s → killAll. Otherwise interrupt if busy, else ignore.
  - Not busy → ignore.
  - keyDown, mouseDown, scroll, mouseDrag, flagsChanged → interrupt.
  - mouseMove → interrupt only after ≥ moveThreshold moves inside moveWindow, and, when minTravel > 0, only if the straight-line distance from the oldest move is ≥ minTravel.
  - keyUp, mouseUp → ignore.
- Tolerances:
  - sensitive: 2 moves in 0.25 s
  - standard: 3 moves in 0.25 s
  - assistive: 3 moves in 0.5 s and ≥48 pt travel
- Busy = commands in flight or keys held, and only in modes that interrupt (drive, dry-run).
- Linux: XInput2 raw events, or libinput/evdev (needs the input group); on Wayland, XTest/RemoteDesktop tag equivalents. Mark own events by tracking posted timestamps.

### 5.6 Audio (`C/Audio.swift`, `LiveSupport.swift`)
- Mic: the default input is converted to 24 kHz mono Int16 and chunked into 40 ms chunks (960 samples), little-endian. The tail is flushed on stop.
- Level = RMS → dBFS mapped −50…0 → 0…1. It drives the listening rings.
- VoicePlayer plays the brain's PCM16 24 kHz chunks as they stream. `flush()` stops queued audio (barge-in); `stop()` shuts down.

### 5.7 Spoken replies (`C/Speech.swift`)
- `Speech.make`: nil if disabled.
  - The system engine uses the chosen voice id; rate maps 0…1 onto the synthesizer's min…max.
  - openai engine with a non-empty key → OpenAISpeech with the local voice as fallback; otherwise local.
- OpenAISpeech:
  - POST `https://api.openai.com/v1/audio/speech`, timeout 20 s, `Authorization: Bearer KEY`, JSON (sorted keys): `{"input":text,"model":"gpt-4o-mini-tts","response_format":"pcm","speed":round2(2^((rate−.5)*2)),"voice":v}`.
  - The voice must be one of alloy, ash, coral, echo, fable, nova, onyx, sage, shimmer; otherwise "alloy". Text is truncated to 4000 chars.
  - Streams the body and plays 4800-byte (100 ms) chunks from the first chunk; lines play in order.
  - On error: log "cloud voice failed: {HTTP n|network error n|error}; using the on-device voice". Fall back if nothing was played yet.
  - `stop()` bumps a generation, clears the queue, flushes the sink and stops the fallback.
- Linux: speech-dispatcher (spd-say / D-Bus) or piper for local.

### 5.8 Private mode summary
- `captureMode=app` with privateApp → targetApp is set and `isPrivate`.
- Frames: only the target's windows, the rest black, cropped; bound to pid + start time. A foreign frame or a reused pid stops capture.
- AX: reads only the bound target. client.state frontmost_app is the target's name or null.
- Drive clicks are refused off the target's windows (`restrictsClicks`).
- With no app picked: the menu shows "Private: no app picked" and ShareConsent's "I understand" is disabled.

---

## 6. Gap analysis: what the Swift client uses that `clients/core` lacks

| # | Feature | Swift | Rust core | Gap |
|---|---|---|---|---|
| 1 | Guide mode | `InputMode.guide` (`K/Protocol.swift:97`), guide refusal "guide_mode: Guide never acts; point, circle or say instead" (`C/Executor.swift:154,172`) | `Mode` has only DryRun/Background/Drive (`R/protocol.rs:62-88`); runner refuses others (`R/runner.rs` parse_args) | Add the Guide variant, the isGuideSafe gate, and the "overlay" via |
| 2 | Show/ink grammar | point X Y "label", point #N, circle, arrow, highlight, clear, `ink ` prefix (`K/Commands.swift:244-276,394-451`) | `point` is NoInput with no args parsed; circle/arrow/highlight/clear → "unknown verb" error (`R/lines.rs:168-170`) | Full parse into structured variants |
| 3 | Other verbs | open "…", hold/release mouse, release all, inspect X Y W H, task add/activate/done, aliases (doubleclick, rightclick, key, hotkey, sleep, finish, write…), lenient cleaning (bullets, `click(10,20)`, smart quotes, trailing backticks) (`K/Commands.swift:148-206`) | Strict grammar only (`R/lines.rs:95-176`) | Step.words also needs this parser |
| 4 | session.create fields | `capture`, `confirmations`, `drive_consent` always, caps incl. live/voice.out, input_backend "none" for dry-run/guide (`C/ClientSession.swift:209-222`, `K/Protocol.swift:100-127,496`) | No capture/confirmations; drive_consent only in drive; caps `["ax.query","ax.elements"]`, ax.elements only with a target (`R/protocol.rs:58,115-126`; `R/session.rs:116-139`) | Add fields and caps |
| 5 | Event-level `frame_seq`/`turn` on computer.commands | `C/ClientSession.swift:462` | `Commands{cmds}` only (`R/protocol.rs:291-294`); a missing per-cmd frame_seq → "no_frame_mapping" (`R/session.rs:304`) | Fill from the event |
| 6 | Async command queue | One at a time, fly-then-act, async wait, generation tickets, per-command results, halt/NACK of queued ids (`C/ClientSession.swift:615-773`) | Executes the whole batch synchronously and sends one results message; `wait` acks immediately as noop (`R/session.rs:250-256`, `R/lines.rs:55-57`); `in_flight` is only set during that sync call, so mid-batch NACK is impossible | Rework into a queue driven by the UI loop |
| 7 | Stale-target check | FrameHistory staleMs 1500, radius 48 (`K/Safety.swift:175-216`) | None | Add |
| 8 | FrameGate / changed_rect / heartbeat / continuous capture | `C/FrameGate.swift`, `Capture.swift:312-342` | `changed_rect: None` always, pull-based `capture_once` (`R/session.rs:155-198`) | Port FrameGate (pure) and heartbeats; frames kept 16 vs 64 |
| 9 | User-stop and resume | `userStop`, `resumeInput` resets the kill switch (`C/ClientSession.swift:289-292,748-751`) | `stopped` is permanent after KillAll; no reset (`R/session.rs:365-379`) | Add stop/resume API |
| 10 | Pointer tolerance and input kinds | sensitive/standard/assistive; flagsChanged, mouseDrag; mode-dependent busy; single-Esc callback (`K/Safety.swift:73-171`, `C/InputTap.swift:58`) | Fixed 3 moves in 0.25 s, no drag/flags, no travel (`R/safety.rs` InputArbiter ~486-519) | Port |
| 11 | Held input release in NACK | `released` list | Always `[]` (`R/session.rs:376`) | Track held keys |
| 12 | Background mode on the whole screen | Allowed: the executor picks the pid at the point or the frontmost app (`C/Executor.swift:155-165`); the app default is background + screen | `check_mode` → "no_target_app" when unbound (`R/safety.rs` check_mode, ~539) | The default mode would refuse everything |
| 13 | Confirm UI | Overlay pill with countdown, hover pause, timeout = no, Return/Esc (`C/UI/BuddyModel.swift:158-177`) | Policy Deny/Approve only (`R/session.rs:257-261`) | Needs a callback/channel to the UI |
| 14 | label.updated semantics | "Paused"/"Listening" → silent halt; drives the overlay state (`C/ClientSession.swift:454-459`) | Pushes to a `labels` Vec (`R/session.rs:247`) | Emit events |
| 15 | task.updated notes; int ids | `K/Protocol.swift:441-471` | `TaskUpdated{task_id:Value,state,title}`, no notes; ignored in handle (`R/protocol.rs:323-328`, `R/session.rs:277`) | Add notes; emit an event |
| 16 | clock.report | Six clocks for History (`K/Protocol.swift:473-482`) | Parsed as `Other` (`R/protocol.rs:359`) | Add the type |
| 17 | ink.draw | `C/ClientSession.swift:524-534` | Other | Add the type |
| 18 | safety.started/finished | Block → overlay error | Other | Add |
| 19 | live.start/stop, live.state/transcript/activity, voice-out media | `C/ClientSession.swift:313-324,483-501,156-159` | Types and send fns missing; binary incoming ignored (`R/session.rs:235`) | Add, plus PCM playback |
| 20 | Audio in | `sendAudio` media kind 2; `input.audio.end {pointer}` (`C/ClientSession.swift:299-309`) | `MediaKind::AudioIn` exists (`R/media.rs`), no send fn; no audio.end | Add, plus mic capture/chunker/level |
| 21 | task.activate/dismiss/finish | `taskAction` (`:311`) | Constants only | Add |
| 22 | ax.result `windows` | `K/Protocol.swift:207-222` | Missing (`R/protocol.rs:233-240`) | Add |
| 23 | ax.query without a target | Answers for the frontmost app (`C/LiveSupport.swift:19-30`) | Returns empty (`R/session.rs:262-276`) | Decide for privacy; Swift reads the frontmost app |
| 24 | Remote wss:// brain, arbitrary path | `BrainLaunch.sessionURL` accepts ws/wss, any host | Loopback ws:// only and path must be /v1/session (`R/transport.rs:157-172`); tungstenite has no TLS | Settings allows a remote URL; Linux should either restrict the field or add TLS |
| 25 | Guide marks / overlay model / Flight / BuddyModel | `C/UI/*` | None | Port into linux-app (pure math, testable) |
| 26 | Brain launch, Keychain, Disclosure, Step.words, history, speech | `K/BrainLaunch.swift`, `C/BrainProcess.swift`, `K/Disclosure.swift`, `C/Speech.swift` | None | Port into linux-app or core |
| 27 | Error events → UI | Overlay error | Log only (`R/session.rs:249`) | Emit |
| 28 | Element dry-run via for `point #N` | "overlay" (`C/Executor.swift:467`) | No point #N | — |
| 29 | Ink clip to target windows | `inkClip` (`:545-551`) | — | UI side |

The protocol type list (`R/protocol.rs:11-55`) already contains every event name. What is missing is payload structs and handling.

---

## 7. Test harness

- **`app/scripts/test.sh`**: runs `swift test`. With Command Line Tools only, it adds the Testing.framework path and rpaths. Arguments pass through (`--filter`).
- **`e2e_background.sh`**:
  1. Starts the real brain `serve --port 8765 --provider fake:scripted --decider local`.
  2. Opens FixtureApp in the background (`open -g`) and locates search-field/search-button via `freefall-client locate`.
  3. Runs `freefall-client connect --mode background --target-app FixtureApp --capture app --confirm yes --once 40`.
  4. Runs `frame_guard.py`: the newest frame shows only FixtureApp.
  5. `brain_ctl.py act "click F" 'type "Jev"' "click B"`.
  6. PASS if the AX result label reads "Results for Jev" and FixtureApp did not become frontmost.
- **`e2e_guide.sh`**:
  1. Fake scripted planner (`FREEFALL_FAKE_SCRIPT_FILE`) on port 8799 replies: say, then `point FX FY "Search here"` (6 px off the field centre), `click`, `type "Jev"`.
  2. Client `--mode guide --overlay --text "where do I search" --once 14`.
  3. PASS requires:
     - a log line `cmd c_N ok point #N "Search here" via=overlay` with `id=search-field` (the brain snapped the point to the element);
     - the "guide point at X,Y" and "overlay landed at X,Y labels ["Search here"]" positions within 1 pt;
     - no click/type reached the client;
     - the field is still empty, the result is still "No search yet", and the frontmost app is unchanged.
- **`ui-shots.sh [overlay|windows|all]`**:
  - Overlay: `freefall-client overlay-demo` per state and theme, plus the BuddySheet (`--sheet`).
  - Windows: `FreefallApp --shot` for popover, onboarding, onboarding-model, onboarding-share, onboarding-try, onboarding-sayhi, disclosure, settings and history in light and dark.
  - Captured with `screencapture -l windowid` / `-R rect` into `.scratch/ui/`.
- **`compare_ui.py MOCK_DIR SHOTS_DIR OUT_DIR`**: crops regions of `mock-final-1440-light.png` and pairs them with the shots at height 560, into `compare-{name}.png`. Crop boxes:
  - buddy-states (97,1182,1343,1414)
  - popover (97,1538,396,2011)
  - onboarding (419,1526,870,1921)
  - say-hi (893,1526,1343,1921)
  - settings (97,2086,675,2534)
  - history (698,2086,1343,2534)
  - confirm-pill (690,205,1240,400)

  The mock files are not in app/. Use them as the visual source for parity if the user has them.
- **`brain_ctl.py`**: JSON-lines client for the brain's owner-only control socket `~/.freefall/control-{FREEFALL_PORT|8765}.sock`. Ops: act (lines), tasks, run_task, task_status, observe (jpeg stripped in output). Timeout `FREEFALL_CTL_TIMEOUT` (default 120).
- **`frame_guard.py "X Y" …`**: gets `observe` from the brain and runs `freefall.privacy.check` on a box around the points (140×160 padding). Fails if the frame shows more than the target.
- **Swift tests that matter for the port** (names under `app/Tests`):
  - Protocol: envelope/media round trip; task_id int and notes string; `everySpecExampleDecodesIntoItsSwiftType`; `clientPayloadsEncodeOnlySpecKeys` (the schema rejects unknown fields); session.create carries capture and confirmations and advertises live caps.
  - Safety: escape twice within 1 s, also when idle; own tagged events ignored; jitter does not interrupt; pointer tolerance (standard default, sensitive 2, assistive 48 pt; background keeps standard); stale targets and heartbeats.
  - Brain launch: venv before uv, then explain; only local URLs start a brain; Demo is always dry-run, Guide allowed; the brain gets only the selected keys; env carries key names; fingerprint; redact; brain URL validation:
    - rejects "", "local-brain", "http://…", "ws:/v1/session", port 99999;
    - accepts the ws local URL and a wss remote URL.
  - Disclosure wording tests (`DisclosureTests.swift`).
  - UI model: `labelsMapToBuddyStates`; `confirmationCountsDownPausesOnHoverAndTimesOutToNo`; `leavingTheWaitingStateAnswersNoOnce`; `bubbleTypesOnThenFades`; `flightArcsUpAndLandsOnTarget`; `companionLandsHoldsAndInkFades`; `marksUseTheFrameMapping`.
  - Guide: every acting command refused in guide; guide never opens an app; show commands post nothing.
  - FrameGate: changed region; sees a few typed characters; gradual changes.
  - Audio: 24 kHz mono, 40 ms LE chunks, level.
  - Speech: cloud starts on the first chunk; stop cancels; errors fall back and never show the key.
  - Keychain draft: a failed replacement keeps the draft; whitespace is not saved.
  - PermissionAdvance: no skip and no advance on revoke.
  - History filter (`historyDetailIgnoresASelectionHiddenBySearch`).
  - Private mode: secure fields never listed; frontmost hidden while a target is set.
- **Rust**: `clients/core/tests/spec.rs` (schema conformance), `session_fake.rs`, `brain_e2e.rs` (real brain with `FREEFALL_PYTHON`, `clients/scripts/fake_brain.py`). `make test-clients`.

### Small inconsistencies to know about
- README says onboarding is "step 4 of 6"; the code has 7 pages.
- `speed` and `countdown` are cosmetic: countdown appears only in the popover's waiting row.
- `confirmStarted` is never set, so waitedMs only shows in sample data.
- Popover steps only ever get done/failed status from live data; active/waiting/todo appear only in shots.
- Changing the mode closes the session without reconnecting. The next ask or hotkey reconnects.
- Swift's status icon running dot is drawn non-template in brand orange.