//! Presence Footsteps for Horizon: a native client mod that replaces
//! vanilla footstep sounds with Presence Footsteps' per-material
//! recorded acoustics.
//!
//! Three entry points, by what the game tells us:
//! - `entity_footstep` (the local player's own steps): full blockmap +
//!   tag + primitivemap lookup, multi-layer acoustics, walk/run by speed.
//! - `play_sound` (every other sound the client starts): block step and
//!   fall sounds from other players and mobs are re-voiced from the
//!   primitivemap alone — the sound engine has no world at hand there, so
//!   only the first layer is kept and the block beneath is unknown.
//!   Local steps are left to `entity_footstep` (position guard below).
//! - `client_tick_post`: samples the local player's motion (walk vs run,
//!   idle time) and plays `wander` layers while standing still.
//!
//! The material/acoustic tables in `data.rs` are generated from the
//! upstream mod's JSON by `tools/generate_tables.py`; the selection logic
//! is plain Rust in `engine.rs`.
//!
//! Upstream: https://github.com/Sollace/Presence-Footsteps (PolyForm Shield
//! License 1.0.0 — see LICENSE-PRESENCE-FOOTSTEPS in this project).

mod data;
mod engine;

use engine::{Decision, StepInput};
use mod_api::{
    self, BlockKey, BlockMetadata, ClientHost, ClientTickPostEvent, EntityFootstepEvent, Flow,
    HostBlockStates, Hooks, LoopContext, PlaySoundEvent, SoundPlay, SoundSource,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Default, Clone, Copy)]
struct Motion {
    pos: [f64; 3],
    /// Horizontal speed in blocks/second.
    speed: f32,
    on_ground: bool,
    /// Consecutive idle ticks (on ground, barely moving).
    idle_ticks: u32,
    last_wander_tick: u64,
}

#[derive(Default)]
struct Mod {
    motion: Mutex<Option<Motion>>,
    tick: AtomicU64,
    steps: AtomicU64,
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn entity_footstep(&self, host: &dyn ClientHost, event: &mut EntityFootstepEvent<'_>) -> Flow {
        let speed = self
            .motion
            .lock()
            .ok()
            .and_then(|m| *m)
            .map(|m| m.speed)
            .unwrap_or(0.0);
        let (block_name, tag_materials) = block_name_and_tag(host, [event.pos.x, event.pos.y, event.pos.z])
            .map(|(n, t)| (Some(n), t))
            .unwrap_or((None, None));
        let seed = seed_for(event.pos.x, event.pos.y, event.pos.z, event.entity, self);
        let input = StepInput {
            block: block_name.as_deref(),
            tag_materials,
            sound: event.sound,
            volume: event.volume,
            step_factor: 0.15,
            pitch: event.pitch,
            muffled: event.muffled,
            sneaking: event.sneaking,
            swimming: event.swimming,
            speed,
            seed,
        };
        match engine::decide(data::BLOCKMAP, data::PRIMITIVEMAP, data::ACOUSTICS, &input) {
            Decision::Vanilla => Flow::Continue,
            Decision::Silent => Flow::Cancel,
            Decision::Play(layers) => {
                play_layers(
                    host,
                    &layers,
                    [
                        event.pos.x as f64 + 0.5,
                        event.pos.y as f64 + 0.5,
                        event.pos.z as f64 + 0.5,
                    ],
                );
                Flow::Cancel
            }
        }
    }

    fn play_sound(&self, _: &dyn LoopContext, event: &mut PlaySoundEvent<'_>) {
        if !event.starting {
            return;
        }
        // Copy what we need; the event borrow is ours to edit afterwards.
        let (identifier, volume, pitch, position, relative) = match event.sound.as_ref() {
            Some(s) => (
                s.identifier.clone(),
                s.volume,
                s.pitch,
                s.position,
                s.relative,
            ),
            None => return,
        };
        if relative || !identifier.starts_with("minecraft:block.") {
            return;
        }
        let is_step = identifier.ends_with(".step");
        let is_fall = identifier.ends_with(".fall");
        if !is_step && !is_fall {
            return;
        }
        if is_step {
            // Local steps belong to entity_footstep (which already decided
            // for them); only re-voice steps away from the local player.
            if let Ok(guard) = self.motion.try_lock() {
                if let Some(m) = *guard {
                    let dx = position[0] - m.pos[0];
                    let dy = position[1] - m.pos[1];
                    let dz = position[2] - m.pos[2];
                    if dx * dx + dy * dy + dz * dz < 2.25 {
                        return;
                    }
                }
            }
        }
        // Fall sounds are named after their step siblings (...fall -> ...step)
        // for the primitivemap lookup, with vanilla's fall factors undone.
        let lookup = if is_fall {
            identifier.replace(".fall", ".step")
        } else {
            identifier.clone()
        };
        let input = StepInput {
            block: None,
            tag_materials: None,
            sound: &lookup,
            volume,
            step_factor: if is_fall { 0.5 } else { 0.15 },
            pitch: if is_fall { pitch / 0.75 } else { pitch },
            muffled: false,
            sneaking: false,
            swimming: false,
            speed: 0.0,
            seed: ((position[0] * 100.0) as u64)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ ((position[1] * 100.0) as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ ((position[2] * 100.0) as u64)
                ^ event.instance.wrapping_mul(0x1656_667B_19E3_7799),
        };
        let decision = if is_fall {
            engine::decide_land(data::BLOCKMAP, data::PRIMITIVEMAP, data::ACOUSTICS, &input)
        } else {
            engine::decide(data::BLOCKMAP, data::PRIMITIVEMAP, data::ACOUSTICS, &input)
        };
        let Some(sound) = event.sound.as_mut() else {
            return;
        };
        match decision {
            Decision::Vanilla => {}
            Decision::Silent => *event.sound = None,
            Decision::Play(layers) => {
                // One sound instance can only become one layer here; the
                // remaining layers are a local-player-only refinement.
                if let Some(first) = layers.first() {
                    sound.identifier = first.sound.to_owned();
                    sound.volume = first.volume.max(0.0);
                    sound.pitch = first.pitch.max(0.01);
                }
            }
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let tick = self.tick.fetch_add(1, Ordering::Relaxed);
        let sampled = host.local_player().and_then(|player| {
            let entity = player.entity();
            let pos = entity.position(host)?;
            let vel = entity.velocity(host)?;
            Some((pos, vel, entity.on_ground(host).unwrap_or(false), entity.is_sprinting(host).unwrap_or(false)))
        });
        let wander_at = {
            let mut slot = match self.motion.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            match sampled {
                Some((pos, vel, on_ground, sprinting)) => {
                    // Entity velocity is blocks/tick; scale to blocks/second.
                    let mut speed =
                        ((vel[0] * vel[0] + vel[2] * vel[2]).sqrt() * 20.0) as f32;
                    if sprinting {
                        speed = speed.max(5.6);
                    }
                    let idle_ticks = if on_ground && speed < 0.2 {
                        slot.as_ref().map(|m| m.idle_ticks + 1).unwrap_or(1)
                    } else {
                        0
                    };
                    let due = idle_ticks > 50
                        && tick.saturating_sub(
                            slot.as_ref().map(|m| m.last_wander_tick).unwrap_or(0),
                        ) >= 100;
                    let last_wander_tick = if due {
                        tick
                    } else {
                        slot.as_ref().map(|m| m.last_wander_tick).unwrap_or(0)
                    };
                    *slot = Some(Motion {
                        pos,
                        speed,
                        on_ground,
                        idle_ticks,
                        last_wander_tick,
                    });
                    if due { Some(pos) } else { None }
                }
                None => {
                    *slot = None;
                    None
                }
            }
        };
        if let Some(pos) = wander_at {
            self.play_wander(host, pos, tick);
        }
    }
}

impl Mod {
    /// Idle weight-shift: Presence plays the material's `wander` layers
    /// after a few seconds standing still, repeating while idle.
    fn play_wander(&self, host: &dyn ClientHost, pos: [f64; 3], tick: u64) {
        let below = [pos[0].floor() as i32, pos[1].floor() as i32 - 1, pos[2].floor() as i32];
        let (block_name, tag_materials) = block_name_and_tag(host, below)
            .map(|(n, t)| (Some(n), t))
            .unwrap_or((None, None));
        let input = StepInput {
            block: block_name.as_deref(),
            tag_materials,
            sound: "",
            volume: 0.15,
            step_factor: 0.15,
            pitch: 1.0,
            muffled: false,
            sneaking: false,
            swimming: false,
            speed: 0.0,
            seed: seed_for(below[0], below[1], below[2], 0, self) ^ tick.wrapping_mul(0x2545_F491),
        };
        if let Decision::Play(layers) =
            engine::decide_wander(data::BLOCKMAP, data::PRIMITIVEMAP, data::ACOUSTICS, &input)
        {
            play_layers(host, &layers, [pos[0], pos[1] + 0.1, pos[2]]);
        }
    }
}

fn seed_for(x: i32, y: i32, z: i32, entity: u32, m: &Mod) -> u64 {
    (((x as i64) << 42) ^ ((y as i64) << 21) ^ (z as i64)
        ^ ((m.steps.fetch_add(1, Ordering::Relaxed) as i64) << 8)
        ^ entity as i64) as u64
}

fn play_layers(host: &dyn ClientHost, layers: &[engine::PlayLayer], at: [f64; 3]) {
    for layer in layers {
        let play = SoundPlay::at(layer.sound, SoundSource::Players, at)
            .with_volume(layer.volume)
            .with_pitch(layer.pitch);
        let _ = host.play_local_sound(&play, layer.delay_ticks);
    }
}

/// The block id at `pos` in the local player's level, plus the materials
/// of the first blockmap tag containing it (exact entries win in the
/// engine). Both are best-effort: the primitivemap covers the rest.
fn block_name_and_tag(host: &dyn ClientHost, pos: [i32; 3]) -> Option<(String, Option<&'static str>)> {
    let player = host.local_player()?;
    let entity = player.entity();
    let level = entity.level(host)?;
    let key: BlockKey = level.block(host, pos)?;
    let name = host.block_states().name(key).ok()?.to_owned();
    let tag = data::TAGMAP
        .iter()
        .find(|(tag, _)| host.block_in_tag(key, tag) == Some(true))
        .map(|(_, mats)| *mats);
    Some((name, tag))
}
