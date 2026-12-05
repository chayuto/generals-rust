# Pixel comparison with the reference renderer: feasibility (2026-12-05)

Stage 3's open item is a pixel comparison of `zh_render` (wgpu on Metal) with the frames of
`GeneralsXZH`. Today the reference runs only `-headless` with `SDL_VIDEODRIVER=dummy`, so it
draws nothing. This note asks whether it can draw **offscreen** on this Mac, with no window
shown, and save frames.

Nothing was run. This is a read of `vendor/GeneralsX` (pinned tree, `build/macos-vulkan`) and of
the SDL3 and DXVK sources fetched into `build/macos-vulkan/_deps`. Paths below are relative to
`vendor/GeneralsX` unless they start with `build/`. Everything marked "unverified" needs a first
run to confirm.

## Summary

- The reference draws through **DXVK (DX8 to Vulkan) on MoltenVK**, with an **SDL3** window as
  the Vulkan surface. `-headless` skips the window, the device and all drawing.
- The reference **has a PNG screenshot feature** (`W3D_TakeCompressedScreenshot`, key-mapped, a
  symbol in the built binary). It reads DXVK's own back buffer, not the screen, so it does not
  need a visible window. Movie capture is `#ifdef _WIN32` and dead on macOS.
- The SDL3 that is already built into the engine (`libSDL3.dylib`) contains the **`offscreen`
  video driver**, which has a Vulkan path through `VK_EXT_headless_surface`. MoltenVK 1.4.2
  (Homebrew) names that extension. With `SDL_VIDEODRIVER=offscreen` the stock binary may run
  non-headless with **no NSApplication, no NSWindow and no Dock icon at all**, and with **no
  rebuild**. This is the recommended first try.
- If that fails, the fallback is the stock window created `SDL_WINDOW_HIDDEN`, which the
  engine only shows at one line; lldb can skip that call. This needs the owner's decision.
- The camera is controllable: `View::set3DCameraLookAt(pos, dir, roll)` pins the reference
  camera to a position and direction, and replays recorded with the camera option carry the
  player's camera per frame.

## 1. How the reference renders, and what `-headless` turns off

### Render path

- DX8 calls go to DXVK (`libdxvk_d3d8.dylib`, `libdxvk_d3d9.dylib` in `build/macos-vulkan`),
  which drives Vulkan through MoltenVK. Cache: `SAGE_USE_MOLTENVK=ON`, `SAGE_USE_SDL3=ON`,
  `SAGE_USE_DX8=OFF` (`build/macos-vulkan/CMakeCache.txt`), `Vulkan_MoltenVK_LIBRARY=/opt/homebrew/lib/libMoltenVK.dylib`
  (1.4.2). The build defines `RTS_RELEASE`, not `RTS_DEBUG` (`compile_commands.json`).
- `GeneralsMD/Code/Main/SDL3Main.cpp:260-330`: `main` calls `SDL_InitSubSystem(SDL_INIT_VIDEO |
  SDL_INIT_AUDIO)`, sets `DXVK_WSI_DRIVER=SDL3`, `SDL_Vulkan_LoadLibrary`, then creates one
  window `SDL_WINDOW_VULKAN | SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIDDEN | SDL_WINDOW_HIGH_PIXEL_DENSITY`
  (1024 x 768), comment "Start hidden, show after D3D init".
- `Core/GameEngineDevice/Source/W3DDevice/GameClient/W3DDisplay.cpp:1034-1048`: `WW3D::Init`,
  then `SDL_ShowWindow(TheSDL3Window)` at **line 1047**. This is the only `SDL_ShowWindow` in the
  engine (grep over `Core` and `GeneralsMD`).
- DXVK's SDL3 WSI gets the instance extensions from SDL
  (`build/macos-vulkan/_deps/dxvk-src-generalsx/src/wsi/sdl3/wsi_platform_sdl3.cpp:43-48`) and
  makes the surface with `SDL_Vulkan_CreateSurface` (`wsi_window_sdl3.cpp:168-175`). So whatever
  surface the SDL video driver makes is the one DXVK presents to.

### What `-headless` does

- `Core/GameEngine/Source/Common/CommandLine.cpp:417-430` (`parseHeadless`): sets
  `m_headless`, no intro, no sizzle, `DX8Wrapper_IsWindowed = false`.
- `SDL3Main.cpp:270-273`: with `m_headless` the SDL video init, Vulkan load and window creation
  are skipped entirely ("skipping SDL3 video/Vulkan window initialization").
- `W3DDisplay.cpp:503-517, 953-1170`: `WW3D::Init`, `Set_Render_Device`, scenes, shaders, the
  2D renderer and the debug display are all behind `!m_headless`.
  `W3DDisplay::update` and `W3DDisplay::draw` return at once (`:2113`, `:2175`).
- `GeneralsMD/Code/GameEngine/Include/GameClient/GameClient.h:244-290` lists what headless
  turns off: the keyboard and mouse, the scenes, the terrain objects, the shroud, the radar
  (`RadarDummy`), the window manager (`GameWindowManagerDummy`), particles, `View` and audio.
- `Core/GameEngine/Source/Common/ReplaySimulation.cpp:65-123`: **with `m_headless` a replay is
  stepped by a bare loop** (`TheGameClient->updateHeadless()`, `TheGameLogic->UPDATE()`), no
  `GameEngine::execute`. **Without it** (lines 65-91) the replay is loaded with
  `TheRecorder->playbackFile` and played through the normal `TheGameEngine->execute()` loop,
  which draws. So `-replay <file>` without `-headless` already plays a replay with rendering.

### What drawing needs from SDL

Only: a Vulkan surface (from a window, `ApplicationHWnd = TheSDL3Window`), a pixel size, and
(for fullscreen only) display queries. Windowed mode needs no focus: `isActive()`
(`SDL3GameEngine.cpp:243`) is not read by the draw path, and `IsIconic` is a stub that returns
0 (`GeneralsMD/Code/CompatLib/Include/wnd_compat.h:48`).

With `-win` and a render size equal to the window size the back buffer is exactly the game
resolution and **the pillarbox path is off** (`Core/Libraries/Source/WWVegas/WW3D2/dx8wrapper.cpp:218-250`:
"No pillarbox needed if backbuffer matches game resolution"). That is what we want: the
frame is the 3D view and UI at the requested size, with no black bars.

## 2. Screenshot and frame dump features

| Feature | Where | Usable on macOS? |
|---|---|---|
| PNG / JPEG screenshot | `Core/GameEngineDevice/Source/W3DDevice/GameClient/W3DScreenshot.cpp:172-250` (`W3D_TakeCompressedScreenshot`), reached by `W3DDisplay::takeScreenShot` (`W3DDisplay.cpp:3438`) and `MSG_META_TAKE_SCREENSHOT_PNG` (`Core/GameEngine/Source/GameClient/MessageStream/CommandXlat.cpp:4694-4699`; key map name `TAKE_SCREENSHOT_PNG`, `MetaEvent.cpp:174`) | Yes. The symbol is in the built binary (`nm`: `W3D_TakeCompressedScreenshot(ScreenshotFormat, int)`). Writes with `stb_image_write` on a detached thread. |
| Old TGA/BMP shot | `Core/Libraries/Source/WWVegas/WW3D2/ww3d.cpp:1326-1420` (`WW3D::Make_Screen_Shot`) | Only called by the W3DView tool. Not wired in the game. |
| AVI movie capture | `ww3d.cpp:1517` (`Start_Movie_Capture`), `:1714` (`Update_Movie_Capture`), called from `End_Render` at `:846`; `W3DDisplay::toggleMovieCapture` (`W3DDisplay.cpp:3433`) | **No.** The bodies are `#ifdef _WIN32`. |
| Frame skip for fast replays | `CommandLine.cpp:1108-1116` (`-jumpToFrame N`), `GameClient.cpp:698-702` | `-jumpToFrame` only sets `-noFPSLimit` here: the `m_noDraw` test is under `#if defined(RTS_DEBUG)` and this build is `RTS_RELEASE`. `-noDraw` is `DEBUG_CRC` only (`CommandLine.cpp:347`). |

### How the frame reaches a file

`W3D_TakeCompressedScreenshot` (`W3DScreenshot.cpp:196-247`):

1. `DX8Wrapper::_Get_DX8_Back_Buffer()` gets DXVK's back buffer surface.
2. `_Copy_DX8_Rects` copies it to a system-memory surface, which is locked and `memcpy`'d.
3. A detached thread (`screenshotThreadFunc`, `:57-140`) converts A8R8G8B8 or R5G6B5 to RGB and
   writes `<userdata>Screenshots\sshot_YYYYMMDD_HHMMSS_mmm.png`.

Notes:

- The readback is from DXVK's back buffer image, which DXVK keeps separate from the
  swapchain image. So it should **not** depend on the swapchain being shown anywhere. This is the
  property that makes an invisible surface enough.
- The path is built with a literal backslash (`W3DScreenshot.cpp:88-97`:
  `strlcat(pathname, "Screenshots\\", ...)`). On macOS, by reading, the file likely lands in the
  user data directory as `Screenshots\sshot_*.png`, next to a stray directory named
  `Screenshots\`. Find it with a glob, and point `HOME` at a scratch directory as
  `tests/cpp_harness/gen_game_start.py` does so nothing lands in the real user data.
- `SurfaceDescription` for the windowed back buffer is `A8R8G8B8` (`dx8wrapper.cpp:1479-1490`),
  so the 32-bit path is taken. No gamma is applied, unlike the old `Make_Screen_Shot`.
- The DX8 `SwapEffect` is `D3DSWAPEFFECT_DISCARD` (`dx8wrapper.cpp:1451`). After `Present` the
  back buffer content is formally undefined. DXVK in practice keeps it, but this is **unverified**.
  Safest is to capture right after `W3DDisplay::draw` returns and before the next
  `Begin_Render` clears, and to check two captures of the same frame are identical.
- The frame includes the UI (control bar, radar, cameos, text). To compare the 3D view only,
  crop to the tactical view rectangle or mask the UI in both images.

## 3. Ways to draw without a visible window

### Option A: SDL `offscreen` video driver, headless Vulkan surface (stock binary, env var only)

- SDL3 here is built with `SDL_OFFSCREEN=ON` (`build/macos-vulkan/CMakeCache.txt:1109`), and
  `strings` on `build/macos-vulkan/_deps/sdl3-build/libSDL3.dylib` finds the `offscreen` driver
  name. The driver (`_deps/sdl3-src/src/video/offscreen/`) makes fake windows, has a fixed
  1024 x 768 XRGB display (`SDL_offscreenvideo.c:129-131`) and a Vulkan path
  (`SDL_offscreenvulkan.c`) that exposes `VK_KHR_surface` + `VK_EXT_headless_surface` and creates
  the surface with `vkCreateHeadlessSurfaceEXT` (`:228-250`).
- Because the driver never touches Cocoa, **no NSApplication is created**: no Dock icon, no
  menu bar, no window server object, nothing that can take focus. SDL's
  `SDL_MAC_BACKGROUND_APP` hint and `activateIgnoringOtherApps` code are in
  `src/video/cocoa/SDL_cocoaevents.m:327-334, 522` and are not reached.
- The engine's `SDL_ShowWindow(TheSDL3Window)` (`W3DDisplay.cpp:1047`) is a no-op on a fake
  window. The window flags (`SDL_WINDOW_VULKAN`, high pixel density) are accepted.
- MoltenVK: `strings` on `/opt/homebrew/Cellar/molten-vk/1.4.2/lib/libMoltenVK.dylib` shows
  `VK_EXT_headless_surface` beside `VK_EXT_metal_surface`. The loader
  (`libvulkan.1.4.363.dylib`) also implements `vkCreateHeadlessSurfaceEXT`. Whether MoltenVK
  makes a **swapchain** on a headless surface that DXVK accepts is **unverified**: this is the
  main risk.
- Other risks, all unverified: the display is fixed at 1024 x 768 (the largest mode the engine
  will list, which is fine for a 4:3 comparison; `buildFilteredResolutions` drops modes taller
  than the display, `W3DDisplay.cpp:690-720`); `SDL_GetWindowSizeInPixels` density is 1.0 so no
  Retina scaling to undo; cursor and text input code in `SDL3Mouse.cpp` may touch a real display;
  `SDL_AUDIODRIVER=dummy` is still needed.
- Run line (no flags beyond the stock engine): `SDL_VIDEODRIVER=offscreen SDL_AUDIODRIVER=dummy
  CNC_GENERALS_ZH_PATH=... GeneralsXZH -win -xres 1024 -yres 768 -noFPSLimit -assetPath ... -replay X.rep`.
  `-win` is `CommandLine.cpp:124`, `-xres`/`-yres` `:507`/`:517`, `-noFPSLimit` `:1093`.

### Option B: stock hidden SDL window, never shown (lldb skips one call)

- The window is created `SDL_WINDOW_HIDDEN` (`SDL3Main.cpp:303`) and the engine shows it at one
  line (`W3DDisplay.cpp:1047`). Under lldb, `breakpoint set -n SDL_ShowWindow` with a command
  `thread return 1` skips it, with **no rebuild**. A rebuild with an env guard around that line
  (applied with a script like `scripts/apply_ffi_seam.py`) is the alternative.
- Other calls that can bring a window forward: `SDL_RaiseWindow` only in
  `SDL3_EnsureNativeFullscreen` (`W3DDisplay.cpp:577`), reached only when not windowed, so pass
  `-win`. DXVK's WSI calls `SDL_SetWindowSize`/`Position` (`wsi_window_sdl3.cpp:47, 86`), which
  do not show a hidden window.
- But `SDL_InitSubSystem(SDL_INIT_VIDEO)` on the Cocoa driver creates an NSApplication. On
  macOS 14 and later SDL does not activate it by default (`SDL_cocoaevents.m:322-334`), but it
  sets the activation policy to Regular, so **a Dock icon and a menu bar app can appear** unless
  `SDL_MAC_BACKGROUND_APP=1` is set (an environment variable of the hint's name is read by SDL;
  `SDL_cocoaevents.m:522`). There is then an `NSWindow` known to the window server, ordered out.
- The MoltenVK surface is a `CAMetalLayer` on that hidden window's view. Presenting to an
  ordered-out window is generally allowed, but whether `nextDrawable` blocks is **unverified**.
- Whether a hidden window that is never ordered front is acceptable is the owner's call: it is
  still a window server object. Flagged in section 6.

### Option C: a build patch for true render-to-texture, no swapchain

- D3D8 `CreateDevice` needs a device window (`hDeviceWindow = _Hwnd`, `dx8wrapper.cpp:1452`) and
  DXVK makes its presenter on it. Removing the swapchain would mean patching DXVK or the wrapper.
  The engine already renders the whole scene into an offscreen texture when pillarboxing
  (`dx8wrapper.cpp:218-330`), but only as part of the present path.
- High effort, high risk, and it changes what is being compared. **Not recommended.** If a patch
  is wanted at all, the useful small one is a frame trigger (`ZH_SHOT_FRAME=N`, call
  `W3D_TakeCompressedScreenshot` after `draw`), not a new render path.

### Option D: a normal visible window

Ruled out by `AGENTS.md` section 3 rule 5.

### Window rule per option

| Option | Window shown | Window server object | Dock icon | Rule 5 ("always `-headless` + `SDL_VIDEODRIVER=dummy`") |
|---|---|---|---|---|
| A offscreen driver | No window of any kind | None (no Cocoa) | No | Not literally met: engine is non-headless, driver is `offscreen` not `dummy`. Owner should amend. |
| B hidden window | Never ordered front | Yes, one ordered-out NSWindow | Only without `SDL_MAC_BACKGROUND_APP=1` | Not met. **Owner must decide.** |
| C patch | As A or B | As A or B | As A or B | As A or B, plus a source patch |
| D visible | Yes | Yes | Yes | Forbidden |

## 4. How a harness can drive it

### Load a replay and stop at frame N

`tests/cpp_harness/gen_game_start.py:119-141` already runs the stock engine under `lldb --batch`
with `-replay`, stopping at a named function. The same shape works non-headless: the replay
plays through `GameEngine::execute` (`ReplaySimulation.cpp:65-91`), each loop being
`GameClient::UPDATE` (which draws, `GameClient.cpp:593, 730`) then `GameLogic::UPDATE`
(`GameEngine.cpp:1030-1061`).

- Break on `GameLogic::update` with condition `m_frame == N` (or on `GameEngine::update`
  checking `TheGameLogic->getFrame()`), then `finish`/step so the frame's `draw` has completed.
  At that stop the back buffer holds the draw of the previous client update, which shows the
  state before logic frame N ran. Define N this way and use the same offset on the port side.
- Replay speed: `-noFPSLimit` (`CommandLine.cpp:1093`) lets render and logic run uncapped.
  Whether the logic is also uncapped is **unverified** (check `FramePacer`). Even if capped,
  30 logic frames a second makes frame 3000 take 100 s of wall time.
- Draw cost is a render per client update, so a deep frame (24000) takes much longer than the
  headless run. Prefer a handful of frames per replay (for example 150, 900, 3000).

### Take the shot

At the stop, in lldb: `expression W3D_TakeCompressedScreenshot((ScreenshotFormat)1, 0)`, then
`continue` for a moment (the file is written on a detached thread, `W3DScreenshot.cpp:243-247`)
before `kill`. Or inject the message `MSG_META_TAKE_SCREENSHOT_PNG` into `TheMessageStream`. No
rebuild is needed. The resulting PNG is RGB at the render size.

### Match the camera

Two routes. The first is better.

1. **Read the reference camera, give it to the port.** At the stop, evaluate
   `TheTacticalView->get3DCameraPosition()` and `get3DCameraDirection()`
   (`W3DView.cpp:895-907`), the view's `m_FOV` (set to 50 degrees in `W3DView.cpp:239`, scaled by
   zoom at `:291`) and the aspect (`Display` width / height). The port's
   `zh_render::view::view_projection` takes a `Camera` with a transform, `view_max` and
   `far_clip`; build it from those numbers. This also checks `default_view_camera` itself, which
   `docs/CLIENT_ARCHITECTURE_PLAN.md` lists as "not yet exact".
2. **Pin the reference to the port's camera.** `View::set3DCameraLookAt(pos, dir, roll)`
   (`Core/GameEngine/Include/GameClient/View.h:205`, `W3DView.cpp:911-921`) builds the camera
   with `Look_At_Dir`, calls `setCameraTransform`, and sets `m_recalcCamera = false`, so
   `updateView` does not move it. Call it from lldb before the frame is drawn
   (`expression TheTacticalView->set3DCameraLookAt(...)`, then step one `update`). The
   FOV still comes from `m_FOV`, so set it to the port's with `setFieldOfView` (`View.h:243`).
3. **Replays that carry the camera.** `MSG_SET_REPLAY_CAMERA` records the player's pivot, angle,
   pitch, zoom and, in this tree, the 3D camera position and direction every frame
   (`Core/GameEngine/Source/GameClient/MessageStream/LookAtXlat.cpp:535-552`), but only in
   single-player and skirmish games, and only when `SaveCameraInReplays` is on (default yes,
   `Core/GameEngine/Source/Common/OptionPreferences.cpp:400-410`; the global is
   `m_saveCameraInReplay`). On playback `GameLogic::onSetReplayCamera`
   (`GameLogicDispatch.cpp:2369-2420`) applies it when `m_useCameraInReplay` is set
   (`UseCameraInReplays` option). Whether the repo's replay corpus holds these messages is
   **unverified**; the port's own replay reader could count them.
   Without it the camera is the default view, set at game start.

Pin with route 1 or 2, so the comparison does not depend on the recorded camera.

### Other determinism points for a clean comparison

- Particles, tracers and animation frames read the client random stream and wall-clock-driven
  frame pacing (`W3DDisplay::update` calls `WW3D::Sync(TheGameLogic->hasUpdated())`):
  expect small differences in effects. Compare terrain, roads, water, shadows and static
  models first; compare units with a tolerance; mask particles.
- Player colours, time of day and the 2D UI must be the same on both sides; start with the UI
  cropped out.
- `headless` skips house-colour recolouring (`docs/CLIENT_ARCHITECTURE_PLAN.md`, R2 second
  slice). A non-headless run gives the reference's real colours for the first time, which
  helps.

## 5. Options ranked by effort and risk

| Rank | Option | Effort | Risk | Needs a rebuild |
|---|---|---|---|---|
| 1 | A: `SDL_VIDEODRIVER=offscreen`, stock binary, lldb or key-less screenshot call | About half a day to first PNG if the MoltenVK headless swapchain works | One unknown: MoltenVK headless swapchain under DXVK. Cheap to find out. | No |
| 2 | B: hidden window, lldb skips `SDL_ShowWindow`, `SDL_MAC_BACKGROUND_APP=1` | About half a day | Window server object; `nextDrawable` on an ordered-out window; needs the owner's yes | No |
| 3 | B with a rebuilt binary (env guard on the `SDL_ShowWindow` line) | One day | As B, plus a vendor patch and rebuild (the vendor tree is read-only by rule, so the patch is applied at build time like `apply_ffi_seam.py`) | Yes |
| 4 | C: render-to-texture patch | Several days | High; changes the thing compared | Yes |

## 6. What needs the owner

- **Option A and B both depart from rule 5 as written** ("always pass `-headless` with
  `SDL_VIDEODRIVER=dummy`"). Reason: drawing needs the engine non-headless, and `dummy` has no
  Vulkan surface support. So the owner has to approve a documented exception: one command, one
  scratch `HOME`, no window.
- **Option A** is the one to approve first: by the read of SDL it creates no window and no
  window server object, so the "no GUI windows, no foreground" intent is met. The decision is
  only about the letter of the rule.
- **Option B** creates an `NSWindow` (hidden) and, without `SDL_MAC_BACKGROUND_APP=1`, a Dock
  icon. Hidden and never ordered front is arguably acceptable ("never run GUI game windows",
  "never bring windows to the foreground"), but it is a window server object, so it is the
  owner's call. Do not run it without a yes.
- `memory/owner-allows-game-window.md` allows `zh-app --window` for the **port**, and says the
  stock engine stays headless. This note asks to relax that for the stock engine, in
  offscreen form only.

## 7. Recommended plan

1. **Owner decision (minutes).** Approve running the stock `GeneralsXZH` non-headless with
   `SDL_VIDEODRIVER=offscreen` and `SDL_AUDIODRIVER=dummy`, as in option A, for one replay on
   one scratch `HOME`. Keep B closed unless A fails and the owner says yes.
2. **Probe (about 2 hours).** Run one replay under lldb with the A environment, no
   screenshot, a breakpoint on `W3DDisplay::draw`. Success is the engine reaching the first
   draw with no Vulkan or DXVK error on stderr (`INFO: Pillarbox` should be absent, as the back
   buffer equals the game size). Watch for `vkCreateHeadlessSurfaceEXT failed`, swapchain
   creation errors, and a hang in `nextDrawable`. If it fails, record the error and stop; do not
   try B without approval.
3. **First image (about 2 hours).** At frame N, call `W3D_TakeCompressedScreenshot` from lldb,
   find the PNG, and check it is the same twice for the same frame.
4. **Harness (about 1 day).** `tests/cpp_harness/gen_render_ref.py`, in the shape of
   `gen_game_start.py`: for each `(replay, frame)`, run the engine, stop at the frame, dump
   the camera (`get3DCameraPosition/Direction`, FOV, size), take the shot, and write the PNGs
   to a scratch directory (not committed: the images derive from retail assets, so keep them
   out of git, in line with rule 2; commit only digests and the camera numbers).
5. **Port side (about 1 day).** Extend `render_replay` to take the reference's camera numbers
   and size, render the same frame, and write a diff. First comparison is terrain only, UI
   cropped, with a per-block mean difference and a structural score, not exact pixels (the
   two renderers use different rasterisers, filtering and MSAA; set the reference's
   `m_antiAliasLevel` to 0 where the option allows).
6. **Use it (open-ended).** Walk the "not yet" lists of the R2 slices: terrain first, then
   roads, water, shadows, models, then particles with a mask.

If step 2 fails, the fallback is B with the owner's approval (about half a day more); option C is
not worth doing for this.

## 8. Unverified list

Nothing here was run, so each of these needs checking in the probe:

- MoltenVK 1.4.2 makes a swapchain on a headless surface that DXVK accepts.
- DXVK's SDL3 WSI works under the offscreen driver (window size and pixel queries, any
  `SDL_SetWindowSize` on a fake window).
- The engine's SDL3 code (cursor, text input, display mode lists) tolerates the fixed
  1024 x 768 fake display.
- The back buffer is intact after `Present` with `D3DSWAPEFFECT_DISCARD` under DXVK.
- `-noFPSLimit` also uncaps the logic rate in a non-headless replay.
- The screenshot file name and directory on macOS (the backslash path).
- `MSG_SET_REPLAY_CAMERA` is present in the replay corpus.

## 9. Results of the first runs (2026-12-05, option A)

The owner approved option A only (`AGENTS.md` section 3 rule 5 carries the exception). The
harness is `tests/cpp_harness/gen_render_ref.py`; the port side is `render_replay` with
`ZH_CAMERA_FILE`. Images stayed in scratch and were deleted; only numbers are recorded here.

### Probe

- `SDL_VIDEODRIVER=offscreen` works with the stock binary and no rebuild. DXVK 2.6.0 makes its
  swapchain on the headless surface: `VK_FORMAT_B8G8R8A8_SRGB`, `IMMEDIATE`, 1024 x 768,
  3 images. No Vulkan or DXVK error; `SDL_SetWindowPosition ... not supported` is harmless.
- No window, no Dock icon and no focus change: the list of non-background processes was the
  same before, during and after every run. The harness checks it every 2 s and kills its own
  lldb session if a new app appears.
- A run to frame 150 takes about 15 s of wall time.
- `-win -xres 1024 -yres 768` draws the tactical view into the top **1024 x 614** of the back
  buffer (`m_height` = 614, view plane aspect 5:3); the bottom 154 rows are the control bar's
  place. Taking the shot at the entry of `W3DInGameUI::draw` gives the world with no UI.
- The screenshot lands as `<user data>/Screenshots\sshot_*.png` (the literal backslash), found
  by a glob.
- Two runs of the same frame and camera differ in 6 pixels of 786,432 (an animated light).
- The options file is `Options_Instance02.ini` on this machine (instance 2), so the harness
  writes the same scratch options to every instance's file. Cloud shadows, light map and other
  LOD settings follow the `StaticGameLOD` preset; `UseCloudMap` is read only with
  `StaticGameLOD = Custom`.

### First comparison: `macos_2p_vanilla_map.rep`, frame 150

Camera pinned with `set3DCameraLookAt` from (60, 2250, 330) towards (60, 2680, 0): only hills and
flat ground, no objects. The port drew with `ZH_NO_OBJECTS=1` and the reference's transform, view
plane, near (10) and far (835) clip. Error is the mean absolute channel difference (0-255),
"over" the share of pixels whose error is over 24.

| Reference | Whole 1024 x 614 view: error / over | Interior with terrain on both sides: error / over | Interior mean brightness, reference / port |
|---|---|---|---|
| High preset (cloud shadows on) | 55.3 / 71.8 % | 20-30 per region | 0.86 |
| `StaticGameLOD = Custom`, no cloud shadows | 48.7 / 54.6 % | 15.1 / 17.5 % | 0.925 |

With the cloud shadows off and the port scaled by 0.925 the interior error is 13.0; over 8 x 8
pixel blocks it is 5.1. Shifting the port by one pixel does not help (best at no shift), so the
geometry lines up. The default camera of the same frame, with the supply depot and the port's
models, gives 40.2 / 60.3 %.

### Visible differences, with likely causes

1. **Map border.** The reference is black outside the playable area, with a soft edge about
   50 px wide; the port draws the border cells' terrain. Likely the permanent shroud of the
   area outside the map boundary (the shroud texture's border), which `render_replay` without
   `--player` does not draw. This is most of the whole-frame error (the left and top regions are
   at 80-100).
2. **Cloud shadows.** The High preset draws moving cloud shadows (`m_useCloudMap`, the cloud
   texture as a second terrain pass); the port has none. They darken the reference by about
   14 % on average.
3. **Overall brightness.** Without clouds the port is still about 7.5 % brighter. Candidates:
   the light map (`m_useLightMap`, a noise texture multiplied over the terrain), the terrain
   lighting (ambient and diffuse from the map's time of day), or the sRGB swapchain format on
   the reference side (the back buffer it reads is `A8R8G8B8`, so likely not).
4. **Texture detail.** The remaining error is high-frequency: crack lines and grain differ at
   the pixel level, not in position. Likely texture filtering and mip selection (the reference's
   `TextureFilter` default is bilinear) and the D3D9 half-pixel offset.
5. **Objects (default camera).** The depot is in the same place and size. The light tower shows
   a white light cone in the port where the reference shows a small red light. Shadows of the
   poles and crates fall the same way on both.

### After the fixes (2026-12-05, second run)

Same replay, frame and camera. Three reference shots: the High preset; `StaticGameLOD = Custom`
with `UseCloudMap = no` and `UseLightMap = yes` ("light map"); and with both `no` ("plain").
The earlier "Custom, no cloud shadows" row above had the light map on (`GlobalData` default). The
interior is now the fixed box x 400-1023, y 160-613 (terrain on both sides in every shot); the
whole view is 1024 x 614. Error / share of pixels over 24.

| Port state | High: whole | High: interior | Light map: interior | Plain: whole | Plain: interior |
|---|---|---|---|---|---|
| Before (no shroud for an observer, no noise) | 55.7 / 72.6 % | 26.0 / 48.7 % | 15.0 / 17.6 % (brightness 0.925) | 47.0 / 52.1 % | 12.4 / 13.1 % (1.007) |
| 1. Observer shroud: black border | 15.0 / 27.1 % | 26.0 / 48.7 % | 15.0 / 17.6 % | 6.8 / 6.6 % | 12.4 / 13.1 % |
| 2. Light map and cloud map | 5.4 / 3.8 % | 9.8 / 7.7 % | 11.7 / 11.5 % (1.009) | 6.8 / 6.6 % | 12.4 / 13.1 % |
| 3. Direct3D 9 pixel centres | 0.8 / 0.2 % | 1.3 / 0.4 % | 2.9 / 0.5 % | 0.8 / 0.2 % | 1.5 / 0.5 % |
| 4. Atlas in five bits a channel | 0.3 / 0.2 % | 0.5 / 0.4 % | - | 0.2 / 0.2 % | 0.3 / 0.5 % (1.002) |

The default camera with objects (High): 40.2 / 60.3 % in the first run, 5.2 / 9.9 % after 1-4,
5.1 / 9.8 % after 5.

What each fix was:

1. **Map border.** `W3DShroud` exists whenever the terrain does and its border pixel holds the
   shroud level, so an observer also sees black beyond the playable area, with the one-cell
   bilinear edge. `build_frame_layers` now builds an all-clear shroud texture when there is no
   local player, so `zh_app` and `render_replay` both draw it.
2. **Cloud shadows and the light map.** `terrainnoise2.nvp` is base x vertex light x cloud x
   light map; both maps are addressed by world x and y over 315 units (`STRETCH_FACTOR`), the
   cloud moved by `TerrainShader2Stage::updateCloud` (-0.02 and -0.03 a second, whole part
   dropped). The reference's offset at frame 150 was (-0.1, -0.15), five seconds, which is what
   the port computes from the logic frame; the harness now prints it (`ZHCLOUD`). Gated by
   `m_useLightMap` and `useCloud()` (`m_useCloudMap`, not at night); the extra blend tiles get
   them too (`ST_ROAD_BASE_NOISE12`). **Item 3 was the light map:** without it the port's
   brightness matches (ratio 1.007, then 1.002 after fix 4); the terrain lighting, time of day and
   sRGB handling needed no change.
3. **Texture detail was the half-pixel offset.** Direct3D 9 puts pixel centres on integer
   coordinates; moving the port's view-projection half a pixel right and down took the
   high-frequency error away (shifts of +0.5 in one axis only, or -0.5, were worse). Texture
   filtering needed no change: the reference's 256-pixel cells are the retail 64-pixel tiles
   replicated 4 x 4 (`readTiles`), and its third and last mip level is the port's quarter-size
   atlas, which this view samples.
4. **Five bits a channel.** `TerrainTextureClass` is `A1R5G5B5` (`pBGR[2]>>3`).
5. **The tower light.** The supply dock model is `ZBSupplyDk_NS`; its beams (`Lightbeam.dds`,
   alpha blended, `CULL_MODE_ENABLE`) were drawn with both faces, twice as bright and wider. Blended
   groups that cull now drop clockwise triangles. At one sample the beam adds about +20 a channel
   in the reference, +45 before and +15 after.

### Objects at the default camera (2026-12-05, third run)

Same replay, frame 150, the High preset, the default camera (from (145.8, 2150.2, 350) at 37.5
degrees down). Whole 1024 x 614 view, error / share over 24, with the per-pixel mean of the
earlier rows (`gen_render_ref.py compare` reports 4.84 / 9.47 % for the first row and
3.56 / 6.71 % for the last; the two scripts do not average the same way).

| Port state | Whole view | Dock region (x 560-1023, y 260-613) |
|---|---|---|
| Before (after fixes 1-5) | 5.09 / 9.77 % | 20.7 / 40.0 % (x 600-1023, y 300-613) |
| 6. Supply boxes by the stored share | 5.01 / 9.88 % | 20.4 / 40.6 % |
| 7. Shadow volume sides face out (+ caster rule, extrusion floor) | 3.81 / 6.92 % | 13.7 / 26.5 % |

6. **Supply boxes.** The dock's `W3DSupplyDraw` model is `ZBSupplyDK_B`: 64 boxes, each the
   sub-object `SUPnn` on its own bone. `updateDrawModuleSupplyStatus` (called by
   `SupplyWarehouseDockUpdate` at creation and at every change) hides the boxes past
   `ceil(total * stored / starting)`; the dock here stores 267 of 400, so 43 show. The port drew all
   64. Sweeping the stored count (0 to 400) confirms the crate set: the dock region is not much
   lower at any count, the rest of its error is the look of the crates (below).
7. **Pole shadows.** The silhouette edges were extruded in sorted-id order, so about half of the
   volume's sides faced in; where a ray passed through a volume above the ground (the light pole's)
   the stencil was left at two, a wide false shadow from the pole top. Each edge now keeps the
   winding of its lit polygon. Without shadows the pole region is at 3.0, with the old ones 6.8,
   now 2.1. Two reference rules came with it but change nothing in this view: a mesh casts unless
   it is alpha tested or blended (`MeshClass::Is_Alpha`/`Is_Translucent`, per mesh, `CAST_SHADOW`
   overriding), and a volume ends at the floor `updateOptimalExtrusionPadding` finds along its
   reach, not the lowest ground of the map.

The red lights are `ZBSupplyDK_A1`: two additive (`ONE`/`ONE`) quads with `PMredlight.tga` that
its looping 41-frame animation moves along the dock's edge (frames 2-20) and then down under the
floor (frames 22-40). The port draws them, but at frame 29 at logic frame 150 (under the floor);
the reference's glow is where the animation puts them near frame 5 to 8. Forcing frame 0 shows the
port's light at the corner, a few pixels from the reference's. So it is the animation clock of the
model (W3D sync time against the logic frame), not the material.

### Animation clock, sub-objects, roads, water and a battle (2026-12-05, fourth run)

`gen_render_ref.py shot --probe <lldb command>` adds commands before `run`; an auto-continuing
breakpoint at `animobj.cpp:796` (`Update_Sub_Object_Transforms`, after `Single_Anim_Progress`,
which is inlined) printed every sync of the 41-frame animations with the logic frame, the frame
reached, `LastSyncTime` and `WW3D::SyncTime`. Error / share over 24 as before; boxes are
inclusive pixel ranges of the 1024 x 614 view.

| Fix | View | Region | Before | After |
|---|---|---|---|---|
| 8. Animation clock lead | frame 150, default camera | red light (x 868-897, y 392-419) | 29.0 / 45.1 % | 26.5 / 41.8 % |
| | | second light (x 930-965, y 430-460) | 33.1 / 53.4 % | 29.4 / 50.5 % |
| | | dock (x 560-1023, y 260-613) | 13.71 / 26.5 % | 13.67 / 26.4 % |
| 9. `HideSubObject`/`ShowSubObject` | frame 2400, two China supply trucks at (1400, 2440) | trucks (x 340-800, y 170-340) | 23.6 / 37.3 % | 22.0 / 35.8 % |
| 9b. `CARRYING` from the box count | same | same | 22.0 / 35.8 % | 22.1 / 35.9 % (the cargo now shows; see below) |
| 10. Light and cloud maps on roads | frame 150, oil derrick pad at (305, 980) | pad (x 520-900, y 220-450) | 16.5 / 27.8 % | 14.7 / 24.9 % |
| | | whole view | 5.37 / 9.5 % | 5.09 / 9.1 % |

8. **Animation clock.** `W3DDisplay::draw` adds `getLogicTimeStepMilliseconds` (33.3 ms) to
   `WW3D`'s logic time at every draw, the load screen's included (`LoadScreen::update` draws). The
   dock's `Set_Animation` happens in `startNewGame`'s object loop; after it come one
   `updateLoadProgress` per occupied slot and five more (`POST_INITIAL_NETWORK_BUILDINGS`,
   `POST_PRELOAD_ASSETS`, `POST_STARTING_CAMERA`, `_2`, `END`): 7 draws on this two-slot replay.
   The probe: the dock was at loop frame 27 at its first sync (logic frame 20) and 36 at frame
   149, `SyncTime` 1433 and 5733 ms, which is 7 steps ahead of the logic frame; the port had 29.
   `LiveClient::load_draws` (`load_screen_draws(occupied slots)`, set by `render_replay`) now
   leads the clock by that many steps; the map's drawables set their animations at time 0, later
   ones at the last frame's draw time. The light is now where the reference's is. The rest of
   both boxes is the dock's crates and edge.
   The reference syncs an animation only when the object renders (`Animatable3DObjClass::Render`),
   and a loop that has gone unsynced for more than two periods restarts at frame 0
   (`Compute_Current_Frame`). The port syncs every drawable every frame, so an object that was off
   screen for a while can be at another loop frame than the reference's; the dock here was first
   drawn at frame 20 (900 ms after its start, under one period), so it does not matter in this view.
9. **Sub-objects.** `HideSubObject`/`ShowSubObject` are parsed per condition state
   (`parseShowHideSubObject`: a name listed again only changes its flag, `None` empties the list;
   a state inherits the default's). `setModelState` applies them to the render object, which keeps
   them until its model changes, and hiding a sub-object hides every sub-object on a bone below its
   bone (`doHideShowBoneSubObjs`). At frame 150 only a GLA worker has such states; at frame 2400
   the workers and the China supply trucks. Before, both trucks drew their cargo; after, both drew
   none, because `CARRYING` was never set: `W3DModelDraw::updateDrawModuleSupplyStatus` sets it on
   the drawable alone (never in the logic's flags) when a supply truck, worker or chinook gains or
   loses a box. With 9b the loaded truck shows its cargo as in the reference. Its number does not
   improve because the moving truck is drawn about 25 pixels (about 5 units) ahead of the
   reference's: the reference draws an earlier position of moving units (not investigated).
10. **Roads.** `RoadShaderPixelShader` (`roadnoise2.pso`, `ST_ROAD_BASE_NOISE12`) multiplies the
    road texture and its vertex colour by the cloud map and the light map, mapped by world position
    as on the terrain; `drawRoads` passes each only when the terrain uses it. Road draws carry
    `terrain_noise`, and the model shader samples the terrain's noise textures, already in its bind
    group. Bridges are not drawn by the port at all (`W3DBridgeBuffer`, cloud map only).

**Water** (frame 150, the lake at (1673-2113, 2315-2695), near the south start; camera from
(1800, 2280, 260) to (1800, 2480, 60)): whole view 8.64 / 10.5 %. The largest difference is the
shore: the port draws the standing water polygon (`renderWater`'s trapezoids) at full alpha up to
its edge, over beach that lies below the water level, where the reference shows sand fading into
water. The reference feathers the edge with destination alpha: the shoreline tiles
(`updateShorelineTile`, `renderShoreLines`) write an alpha from a lookup texture of the water depth
over `TransparentWaterDepth` (capped at `TransparentWaterMinOpacity`), the back buffer is cleared
to that minimum opacity (`Begin_Render`), and the water blends `DESTALPHA`/`INVDESTALPHA`
(`m_showSoftWaterEdge`). Porting it needs the terrain pass to write that alpha into the colour
target and the water pipeline to blend by it. Second: some shrubs near the shore are missing in
the port, and the palms are brighter.

**Battle** (not compared): in `macos_2p_vanilla_map.rep` the port's first weapon fire after frame 5000
comes at about frame 13863 (`ZH_WAIT_FIRE=1 ZH_FOCUS_FX=1`, at (1004, 918)), but the reference
shot at frame 13866 shows a 1024 x 768 view (no control bar) and no objects at that place: the
recorded game has ended there in the reference, so the port is past the replay's end. A battle
view needs another corpus replay with fighting before its end. That shot does show a road
difference: the reference's road there is a speckled gravel texture, the port's a darker
tracked one (another road type or texture choice; not investigated).

### Soft water, positions, animation and bridges (2026-12-05, fifth run)

`gen_render_ref.py shot --objects` prints each object's logic position and its drawable's
transform (`ZHOBJ`) at the drawn frame; `render_replay` prints the same with `ZH_LIST_OBJECTS=1`
(and the bridges, and the replay's frame count), and `ZH_FIRE_LOG=n` prints the shots so far every
`n` frames.

| Fix | View | Region | Before | After |
|---|---|---|---|---|
| 11. Soft water shore | frame 150, the lake (camera from (1800, 2280, 260) to (1800, 2480, 60)) | whole view | 8.31 / 9.97 % | 4.36 / 6.21 % |

11. **Soft water shore.** `updateShorelineTile` keeps every terrain cell with a corner under the
    water (and none outside a water area) where a corner is above the water or less than
    `TransparentWaterDepth * TransparentWaterMinOpacity` under it, with
    `t = (water - terrain) / (depth * opacity)` at each corner. `renderShoreLinesSorted` draws them
    after the base terrain passes with only the alpha written (`m_destAlphaTexture`: `t` clamped
    to `0..opacity`); every other pass writes colour only, and `Begin_Render` clears the alpha to
    the minimum opacity. A lake (`drawTrapezoidWater`, not a river) then blends `DESTALPHA` /
    `INVDESTALPHA`. In the port: `water::shoreline_vertices`, the `shoreline` pipeline (alpha
    only), `Blend::DestAlpha`, colour-only writes elsewhere, the clear's alpha, and an opaque
    readback. With the retail `Water.ini` (opacity 1, depth 3) deep water came out opaque, while
    the reference showed the lake bed through it: an lldb probe of `TheWaterTransparency` gave a
    map override of 0.6 and 8 from the map's `map.ini`, which the port never read.
    `GameDataLoader::map_water_transparency` reads it for `render_replay`; `zh_app` still builds
    its water rules before the map is known.
12. **Animation only when drawn.** `Animatable3DObjClass::Render` updates the sub-object
    transforms, which stores the frame the clock has reached; an object that is not drawn keeps
    its last frame and sync time, and a loop unseen for more than two periods restarts at frame 0
    (`Compute_Current_Frame`, already ported). The port poses at the clock's frame for the draw
    time (`Playing::frame_at`) and stores it only for the drawables a frame drew
    (`FrameLayers::drawn` to `LiveClient::sync_drawn`); `render_replay`, which draws no view on its
    way to the frame, syncs every drawable each frame (`sync_all`), so its numbers do not change.
    A bone query does not store the frame (the reference's does). `zh_app` sets the clock's lead
    (`load_draws`) from the game's occupied slots (`Logic::occupied_slots`: the replay's slots,
    or the skirmish's human and computer players).

**Moving units.** At frame 2400 (camera from (1400, 2240, 260) to (1400, 2440, 0)) the reference's
logic positions and drawable transforms of all 171 objects equal the port's to 0.01, and the
supply trucks are drawn in the same place. The reference does not interpolate a drawable's position
between logic frames: `Drawable::applyPhysicsXform` interpolates only the locomotor's pitch, roll,
yaw and height by `getLogicFramePhase`, and the drawable takes the object's transform at each logic
step. `render_replay` draws the current pose, as the reference does at the logic rate. `zh_app`'s
`pose_trail` lerps positions by the pacer's phase, which equals 1 at the logic rate (a logic
frame every client frame), so it draws the current pose there too; above the logic rate it draws
between the last two steps, where the reference draws the last.

**Bridges.** No corpus map has one: `ZH_LIST_OBJECTS` lists no bridge and no bridge object on any
of the six replays, so there is nothing to compare. What a port needs (`W3DBridgeBuffer.cpp`): the
pairs of `FLAG_BRIDGE_POINT1`/`POINT2` map objects, the template's model by damage state
(`BridgeModelName`, `...Damaged`, `...ReallyDamaged`, `...Broken`, with `Texture...`), the
sub-objects `BRIDGE_LEFT`, `BRIDGE_SPAN` and `BRIDGE_RIGHT` measured along x, the spans repeated
for the length and the whole stretched to it, vertex lighting by the terrain lights
(`doTheLight`), the cloud map but not the light map, `SC_ALPHA_DETAIL` (alpha test, no culling),
drawn after the roads and scorches. Towers are made only for landmark bridges, as ordinary
objects. The logic side (`bridge_load`, damage states) is already ported.

**Battle.** Shots so far by frame (`ZH_FIRE_LOG`): `macos_6p_custom_map.rep` (22058 frames) has 10
by frame 14000; `macos_2p_custom_map.rep` (15596 frames) fires from about frame 13000 (116 shots
by 14000, 443 by 15000), but few combat units are on the map then. Not compared yet.

### Not yet

- Reflections; bridges are not drawn (no corpus map has one); `zh_app` does not read the map's
  `map.ini` water transparency.
- A battle view (above), and the road texture at (1004, 918).
- The oil derrick's two lamp posts on its pad (frame 150, (305, 980)) are missing in the port.
- The supply dock's crates look taller and brighter than the reference's; buildings and palms in
  general are brighter (the oil derrick, the China supply center).
- The `StaticGameLOD` preset is not applied, so the gates read `GameData.ini` (both maps on, as
  High).
- Mip levels for views closer than the default one (the reference's first two levels are the
  replicated texels).
