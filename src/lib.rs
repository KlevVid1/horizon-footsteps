//! Presence Footsteps for Horizon: a native client mod that replaces the
//! vanilla footstep sounds of the local player with Presence Footsteps'
//! per-material acoustics (its own recorded sample packs), via Horizon's
//! `entity_footstep` hook.
//!
//! The material/acoustic tables in `data.rs` are generated from the
//! upstream mod's JSON by `tools/generate_tables.py`; the selection logic
//! is plain Rust in `engine.rs`. Other entities' footsteps are not covered:
//! the hook today only fires for the local player.
//!
//! Upstream: https://github.com/Sollace/Presence-Footsteps (PolyForm Shield
//! License 1.0.0 — see LICENSE-PRESENCE-FOOTSTEPS in this project).

mod data;
mod engine;

use engine::{Decision, StepInput};
use mod_api::{
    self, BlockMetadata, ClientHost, ClientTickPostEvent, EntityFootstepEvent, Flow,
    HostBlockStates, Hooks, SoundPlay, SoundSource,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Default)]
struct Mod {
    /// Last sampled local-player position and speed (blocks/second),
    /// refreshed by `client_tick_post` to choose walk vs run acoustics.
    motion: Mutex<Option<([f64; 3], f32)>>,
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
            .map(|(_, s)| s)
            .unwrap_or(0.0);
        let block = block_name_at(host, [event.pos.x, event.pos.y, event.pos.z]);
        let seed = ((event.pos.x as i64) << 42)
            ^ ((event.pos.y as i64) << 21)
            ^ (event.pos.z as i64)
            ^ ((self.steps.fetch_add(1, Ordering::Relaxed) as i64) << 8)
            ^ event.entity as i64;
        let input = StepInput {
            block: block.as_deref(),
            sound: event.sound,
            volume: event.volume,
            pitch: event.pitch,
            muffled: event.muffled,
            sneaking: event.sneaking,
            swimming: event.swimming,
            speed,
            seed: seed as u64,
        };
        match engine::decide(data::BLOCKMAP, data::PRIMITIVEMAP, data::ACOUSTICS, &input) {
            Decision::Vanilla => Flow::Continue,
            Decision::Silent => Flow::Cancel,
            Decision::Play(layers) => {
                let at = [
                    event.pos.x as f64 + 0.5,
                    event.pos.y as f64 + 0.5,
                    event.pos.z as f64 + 0.5,
                ];
                for layer in layers {
                    let play = SoundPlay::at(layer.sound, SoundSource::Players, at)
                        .with_volume(layer.volume)
                        .with_pitch(layer.pitch);
                    let _ = host.play_local_sound(&play, layer.delay_ticks);
                }
                Flow::Cancel
            }
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let sampled = host.local_player().and_then(|player| {
            let entity = player.entity();
            let pos = entity.position(host)?;
            Some((pos, entity.is_sprinting(host).unwrap_or(false)))
        });
        let mut slot = match self.motion.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        match sampled {
            Some((pos, sprinting)) => {
                let speed = match *slot {
                    Some((prev, _)) => {
                        let dx = pos[0] - prev[0];
                        let dy = pos[1] - prev[1];
                        let dz = pos[2] - prev[2];
                        // 20 client ticks per second.
                        ((dx * dx + dy * dy + dz * dz).sqrt() * 20.0) as f32
                    }
                    None => 0.0,
                };
                // Sprinting counts as running even between position samples.
                let speed = if sprinting { speed.max(5.6) } else { speed };
                *slot = Some((pos, speed));
            }
            None => *slot = None,
        }
    }
}

/// The block id at `pos` in the local player's level, when the host can
/// name it (the primitivemap fallback covers everything else).
fn block_name_at(host: &dyn ClientHost, pos: [i32; 3]) -> Option<String> {
    let player = host.local_player()?;
    let entity = player.entity();
    let level = entity.level(host)?;
    let key = level.block(host, pos)?;
    host.block_states().name(key).ok().map(str::to_owned)
}
