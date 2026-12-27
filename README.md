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
   `blockmap.json` first, then `primitivemap.json` by vanilla step sound
   (with its `volume_pitch` substrate), so blocks from other mods that use
   vanilla sound types also get material sounds.
2. Evaluates the material's acoustic from `config/acoustics/*.json`:
   basic layers with volume/pitch percent rolls, simultaneous layers,
   delayed echoes, chance layers and weighted probability picks.
3. Cancels the vanilla step and plays the layers at the stepped block with
   `ClientHost::play_local_sound`, choosing walk vs run layers from the
   player's sampled speed (sprinting counts as running).

`NOT_EMITTER` blocks stay silent, `VANILLA` and unknown blocks keep the
vanilla sound, and wading/swimming steps use the `swim_water` acoustic.

## Project layout

- `src/lib.rs` — the Horizon hooks (`entity_footstep`, `client_tick_post`
  for speed sampling).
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

- Only the local player's own footsteps: the Horizon hook does not yet
  cover other entities (mobs, other players), so quadruped/winged/golem
  locomotion sounds and footsteps heard from other players are absent.
- No landing (`land`) or idle-weight-shift (`wander`) layers: the hook
  fires per step only. Walk/run, delayed layers and probability picks
  are ported.
- Blockmap tag keys (`#minecraft:planks`, …) are skipped — the footstep
  event carries no tag data. Blocks covered only by a tag fall back to
  the primitivemap by their vanilla sound type, which resolves to the
  same material in practice.
- Secondary materials (`granite -> stone,ore`) play as an occasional
  quieter accent layer (25% chance), approximating Presence's layered
  associations.
