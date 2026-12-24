# Decisions and known differences

This page lists owner decisions about how the port is built, and the places where the port
knowingly differs from the reference. The numbers are kept because code cites them ("item
12"). A settled item says so and stays as a one-line record. Work that is still to do lives
in [UNPORTED_INVENTORY.md](UNPORTED_INVENTORY.md), which a script checks against the
sources, and in [STATUS.md](STATUS.md). The long notes on gaps found while porting module by
module were dropped on 2026-12-06. Nearly all of them predate whole games matching. They are
in the git history of this file.

## Decisions

1. **Where dock state lives.** Settled 2026-11-27 (follow the C++): in the dock module,
   reached through `DockFacet`.
2. **Default `XferSave` version.** Still open. The reference library is built with
   `RETAIL_COMPATIBLE_XFER_SAVE=1`. With the `retail-xfer-save` feature off, some modules
   write a version one higher than the reference: `PoisonedBehavior` 3 against 2, and
   `FlammableUpdate` 2 against 1. The golden tests that touch them strip or compare the
   extra field separately (`golden_wp53_c1`, `golden_pkt330_327_fire`,
   `golden_s13_weapon_firing`). Whole games and saves are compared with the reference's own
   build settings. Should the default features match the reference?
3. **AI random-number draws.** Still open (#105). Stand-in random draws remain in
   `SimContext`: four in `ai_init_state_machine` and one in `ai_idle`
   (`sim/ai_orders.rs`). (`ai_construct` now only chooses the locomotor set.) Whole games
   match with them, but they aren't checked one by one against the module's own draws.
4. **Shared and redirected passenger lists.** Settled 2026-11-26: do what a faithful port does.
   The contain getters take `(sim, ctx)`, as the C++ virtuals reach the tunnel tracker and
   the rider's contain module.
5. **Containment override hooks.** Settled 2026-11-26: follow the C++ virtual calls
   (`admit`, `encloses`, `special_overlord_style` on `ContainBehavior`).
6. **`LandMineFacet::set_scoot_parms`.** Settled 2026-11-27: it takes the sim and context.
7. **Minefield placement queries.** Settled 2026-11-27: the overlap query, footprint
   operations and cliff cells are ported.
8. **Where a bridge's tower table lives.** Settled 2026-11-27: in `BridgeBehavior`, reached
   through `BridgeFacet`.
9. **Where barrel counts come from.** Done 2026-11-28: `object/model_bones.rs` reads them from
   the model's bones, loaded at game start.
10. **How the port reaches the playable game.** Decided by the owner on 2026-11-27: the whole
    game is to be Rust, with no C++. Swapping Rust modules into the C++ engine
    (`zh_ffi`, `scripts/swap_candidates.py`, [BASELINE.md](BASELINE.md)) stays only as a test
    tool. `zh_ffi` is frozen.
11. **Porting the unit AI.** Done 2026-12-02, in slices S0 to S21 ([AI_PORT_PLAN.md](AI_PORT_PLAN.md)).
12. **External crates.**
    - The simulation, asset readers, client core and network crates take no external crates.
    - The owner approved `wgpu` and `winit` on 2026-12-02, and `fontdue`, `cpal` and
      `symphonia` on 2026-12-03. Each is allowed in one crate only: `wgpu` and `fontdue` in `zh_render`, `winit` in `zh_app`, and `cpal` and `symphonia` in `zh_audio`.
    - Ask before adding any other crate. For example, there is no compression or image crate,
      so `zh_render` has its own deflate and PNG code.
    - Bink video is decoded by `zh_video`, written here, with no C library.
    - The owner asked for the Windows client on 2026-12-24, which lifts "macOS only for now"
      (2026-12-02): `zh_render` builds `wgpu`'s Direct3D 12 and Vulkan backends on Windows and
      Vulkan on Linux, beside Metal on macOS. No crate was added to the list.
13. **Versions of the port's own save chunks.** Decided by the owner on 2026-12-07:
    `CHUNK_ZhExtra` (then version 18) and the hidden AI state (then version 10) go back to
    version 1, and their old-version branches are deleted. No saves are released, so saves
    made before the reset stop loading. From then on, bump a version only once saves are
    released.

## Where the reference has undefined or crashing behaviour

The port can't copy these behaviours, so it picks a safe value:
- **`BridgeScaffoldBehavior`:** zero speed on a zero-length leg gives NaN positions. The
  reference then destroys the object from outside the module; the port does not.
  `gen_wp53_c1.cpp` excludes those inputs.
- **`FloatUpdate`:** over dry ground the reference writes an uninitialised `waterZ`. The port
  writes 0.
- **`Path::xfer`:** the reference writes uninitialised stack memory. The port writes zero.
- **`ProneUpdate`:** for an object without a drawable, where the reference would crash, the
  port skips the model condition.
- **`CaveContain`:** where the reference dereferences a null tracker, the port does nothing.
- **`CaveSystem`:** where the reference runs out of memory on a negative index, the port
  ignores the index.
- **`PulseFX`:** an unknown name stays set in the port. In the reference it becomes null.
- **`set_wake_frame`:** it saturates where the reference wraps. No INI duration reaches it.

## Where the port is stricter or looser than the reference

- **`IniReader::read_block_fields`** skips a line that is not valid UTF-8. The reference reads
  it byte by byte. No retail file is known to depend on it.
- **`IniReader::init_from_ini`** returns `UnknownToken` for a field with no table entry. The
  reference only runs `DEBUG_CRASH`, a no-op, and keeps parsing. `GameDataLoader` skips and
  counts such fields.
- **`WeaponTemplate::get_delay_between_shots`** (`retail-crc` only) returns the maximum when the
  minimum exceeds it, where the retail random helper draws a value. The default build
  matches.
- **Manifest entries:** `PKT-307`, `PKT-343` and `PKT-364` are header-only manifest entries for
  modules ported under other packets (`PKT-308`, `PKT-281`, `PKT-233`). `PORT_MAP.md` still
  counts them as unported.
