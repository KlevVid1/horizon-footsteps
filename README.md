# Presence Footsteps for Horizon

Walking should sound like walking. This is a Horizon (Rust Minecraft
client) native-mod port of Presence Footsteps: instead of vanilla's
short step samples, your own footsteps use Presence Footsteps' recorded
per-material sounds — creaking wood, tapping stone, rustling grass,
chiming glass — picked to match the block under your feet.

Upstream mod (Fabric/Java): https://github.com/Sollace/Presence-Footsteps

## How it works

Horizon fires the client-side `entity_footstep` hook before every vanilla
step of the local player, naming the block stepped on, the vanilla step
sound and volume/pitch the game is about to play, and the
muffled/sneaking/swimming flags. This mod:

1. Resolves the block's Presence material — exact block from
   `blockmap.json` first, then the block's tags (`#minecraft:planks`, …)
   via the host's merged-tag membership, then `primitivemap.json` by
   vanilla step sound (with its `volume_pitch` substrate), so blocks from
   other mods that use vanilla sound types also get material sounds.
2. Evaluates the material's acoustic from `config/acoustics/*.json`:
   basic layers with volume/pitch percent rolls, simultaneous layers,
   delayed echoes, chance layers and weighted probability picks.
3. Cancels the vanilla step and plays the layers at the stepped block with
   `ClientHost::play_local_sound`, choosing walk vs run layers from the
   player's sampled speed (sprinting counts as running).

`NOT_EMITTER` blocks stay silent, `VANILLA` and unknown blocks keep the
vanilla sound, and wading/swimming steps use the `swim_water` acoustic.

Two more moments are covered outside the per-step hook:

- **Other entities.** The `play_sound` hook sees every sound the client
  starts, so block step and fall sounds from other players and mobs are
  re-voiced too — from the primitivemap alone (no world at hand inside
  the sound engine), keeping the first acoustic layer. Landing thuds
  (`land`) for everyone, local player included, come from here as well.
- **Idle shifts.** Standing still for a couple of seconds starts playing
  the material's `wander` layers under your feet, repeating while idle.

## Project layout

- `src/lib.rs` — the Horizon hooks: `entity_footstep` (local steps),
  `play_sound` (other entities' steps and all landings), and
  `client_tick_post` (speed sampling and idle `wander`).
- `src/engine.rs` — pure Rust selection logic, unit-tested without the game.
- `src/data.rs` — generated tables (937 blocks, 134 sound types, 83 materials).
- `tools/generate_tables.py` — regenerates `src/data.rs` and copies the
  sound assets from an upstream checkout:
  `python3 tools/generate_tables.py <presence-checkout> .`
- `assets/presencefootsteps/` — the upstream stereo sound pack
  (`sounds.json` + 455 `.ogg` files), copied unchanged.

## Build and install

In the Horizon launcher's Mods page, use **Add from GitHub** with this
repository's link (`https://github.com/KlevVid1/horizon-footsteps`): the
launcher takes the `.hmod` from the latest release and compiles the mod
for your game build (native-code trust required).

Native mods are compiled by the launcher against the exact Horizon build
pinned in `horizon-mod.toml`. To build locally:

```sh
cargo horizon-mod build   # packs target/horizon-mod/presence-footsteps.hmod
```

Share the `.hmod`; the player's launcher compiles it on install
(native mods require the launcher's native-code trust setting).

## Sources and license

Portions of Presence Footsteps are included (its JSON tables and recorded
sounds). Presence Footsteps is © its authors, licensed under the PolyForm
Shield License 1.0.0 — see `LICENSE-PRESENCE-FOOTSTEPS`. This port's own
Rust code is new work written against Horizon's public mod API.

## Limitations vs. the Java mod

- Other players' and mobs' footsteps go through `play_sound`, which has
  no world at hand: they are re-voiced from the primitivemap by sound
  type only, with a single layer and no walk/run distinction, and
  quadruped/winged/golem locomotion is not distinguished.
- Landing and idle-`wander` timings are approximations (wander starts
  after ~2.5 s idle and repeats every ~5 s); biome variance and
  equipment-based layers from the Java mod are not ported.
- The `*.wet` blockmap substrate (wet variants of ground materials) is
  not applied.
- Secondary materials (`granite -> stone,ore`) play as an occasional
  quieter accent layer (25% chance), approximating Presence's layered
  associations.
