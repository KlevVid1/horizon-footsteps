//! Pure selection logic ported from Presence Footsteps (Java): material
//! lookup (blockmap, then primitivemap by vanilla step sound + substrate)
//! and acoustic layer evaluation (basic / delayed / chance / probability).
//! No Horizon types here, so this file unit-tests without the game.

/// One playable layer of an acoustic (Presence's `BasicAcoustic`, plus the
/// flattened delay / chance / probability wrappers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub sound: &'static str,
    /// Percent ranges from the acoustic JSON (`volume` / `pitch`).
    pub vol_min: f32,
    pub vol_max: f32,
    pub pitch_min: f32,
    pub pitch_max: f32,
    /// `delayed` wrapper converted from ms (50 ms per tick).
    pub delay_ticks: u32,
    /// Percent: independent chance, or weight share inside a `group`.
    pub chance: f32,
    /// Non-zero: layers form one probability pick (play exactly one).
    pub group: u32,
}

pub struct AcousticDef {
    pub material: &'static str,
    pub walk: &'static [Layer],
    pub run: &'static [Layer],
    pub wander: &'static [Layer],
    pub land: &'static [Layer],
}

/// Which event set of an acoustic to evaluate.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LayerKind {
    Walk,
    Run,
    Wander,
    Land,
}

pub struct PrimitiveEntry {
    pub sound: &'static str,
    /// `volume_pitch` substrate (`SoundType` volume/pitch), when pinned.
    pub substrate: Option<&'static str>,
    pub materials: &'static str,
}

/// Tiny deterministic RNG (xorshift64*): seeded per step from the block
/// position and a counter, so no `rand` dependency and no shared state.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next_f32(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        if max <= min {
            return min;
        }
        min + (max - min) * self.next_f32()
    }
    pub fn percent(&mut self) -> f32 {
        self.next_f32() * 100.0
    }
}

/// What the hook should do with a step.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    /// Leave the vanilla sound alone (unknown material / `VANILLA`).
    Vanilla,
    /// Drop the vanilla step and play nothing (`NOT_EMITTER`, empty acoustic).
    Silent,
    /// Drop the vanilla step and play these layers.
    Play(Vec<PlayLayer>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayLayer {
    pub sound: &'static str,
    pub volume: f32,
    pub pitch: f32,
    pub delay_ticks: u32,
}

pub struct StepInput<'a> {
    /// Block id (`minecraft:oak_planks`), when the host could name it.
    pub block: Option<&'a str>,
    /// Materials of the first blockmap tag containing the block, when the
    /// host's merged tags answered (exact block entries win over tags).
    pub tag_materials: Option<&'static str>,
    /// Vanilla step sound event the game is about to play.
    pub sound: &'a str,
    pub volume: f32,
    /// Vanilla factor already applied to `volume` (0.15 for steps, 0.5 for
    /// fall sounds; muffled steps use 0.05 and are handled separately).
    pub step_factor: f32,
    pub pitch: f32,
    pub muffled: bool,
    pub sneaking: bool,
    pub swimming: bool,
    /// Horizontal speed of the player in blocks/second (run vs walk).
    pub speed: f32,
    pub seed: u64,
}

fn materials_of(value: &str) -> &str {
    value
}

/// Resolve the material list for a step: exact blockmap first, then the
/// primitivemap by sound + substrate, mirroring Presence's `StateLookup`
/// then `PrimitiveLookup` fallback (modded blocks on vanilla sound types).
pub fn resolve_materials(
    blockmap: &[(&'static str, &'static str)],
    primitivemap: &[PrimitiveEntry],
    block: Option<&str>,
    tag_materials: Option<&'static str>,
    sound: &str,
    volume: f32,
    pitch: f32,
    muffled: bool,
) -> Option<&'static str> {
    if let Some(b) = block {
        if let Some((_, v)) = blockmap.iter().find(|(k, _)| *k == b) {
            return Some(materials_of(v));
        }
    }
    if let Some(t) = tag_materials {
        return Some(t);
    }
    // SoundType volume/pitch recovered from the event's step factors
    // (vanilla: 0.15 dry / 0.05 muffled, muffled pitch x0.8).
    let (svol, spitch) = if muffled {
        (volume / 0.05, pitch / 0.8)
    } else {
        (volume / 0.15, pitch)
    };
    let wanted = format!("{svol:.2}_{spitch:.2}");
    let mut base = None;
    for e in primitivemap {
        if e.sound != sound {
            continue;
        }
        match e.substrate {
            Some(s) if s == wanted => return Some(e.materials),
            Some(_) => {}
            None => base = Some(e.materials),
        }
    }
    base
}

fn acoustic<'a>(table: &'a [AcousticDef], material: &str) -> Option<&'a AcousticDef> {
    table.iter().find(|a| a.material == material)
}

/// Evaluate one event's layers: chance gates, one pick per probability
/// group, percent ranges rolled into absolute volume/pitch.
fn evaluate(
    layers: &[Layer],
    rng: &mut Rng,
    vol_scale: f32,
    pitch_scale: f32,
    out: &mut Vec<PlayLayer>,
) {
    let mut groups_seen: Vec<u32> = Vec::new();
    for l in layers {
        if l.group != 0 {
            if groups_seen.contains(&l.group) {
                continue;
            }
            groups_seen.push(l.group);
            // weighted pick among this group's layers
            let total: f32 = layers
                .iter()
                .filter(|x| x.group == l.group)
                .map(|x| x.chance)
                .sum();
            let mut ticket = rng.percent() / 100.0 * total;
            let mut chosen = None;
            for x in layers.iter().filter(|x| x.group == l.group) {
                ticket -= x.chance;
                if ticket <= 0.0 {
                    chosen = Some(x);
                    break;
                }
            }
            if let Some(c) = chosen.or_else(|| layers.iter().find(|x| x.group == l.group)) {
                out.push(PlayLayer {
                    sound: c.sound,
                    volume: (rng.range(c.vol_min, c.vol_max) / 100.0) * vol_scale,
                    pitch: (rng.range(c.pitch_min, c.pitch_max) / 100.0) * pitch_scale,
                    delay_ticks: c.delay_ticks,
                });
            }
        } else if l.chance >= 100.0 || rng.percent() < l.chance {
            out.push(PlayLayer {
                sound: l.sound,
                volume: (rng.range(l.vol_min, l.vol_max) / 100.0) * vol_scale,
                pitch: (rng.range(l.pitch_min, l.pitch_max) / 100.0) * pitch_scale,
                delay_ticks: l.delay_ticks,
            });
        }
    }
}

/// Decide what to play for one footstep. `running` selects the run layer
/// set, falling back to walk when a material has no run acoustic.
pub fn decide(
    blockmap: &[(&'static str, &'static str)],
    primitivemap: &[PrimitiveEntry],
    acoustics: &[AcousticDef],
    input: &StepInput<'_>,
) -> Decision {
    decide_inner(blockmap, primitivemap, acoustics, input, None, 1.0)
}

/// Decide a landing (fall sound): the material's `land` layers, falling
/// back to walk. The caller feeds the fall sound's volume/pitch with
/// `step_factor` 0.5.
pub fn decide_land(
    blockmap: &[(&'static str, &'static str)],
    primitivemap: &[PrimitiveEntry],
    acoustics: &[AcousticDef],
    input: &StepInput<'_>,
) -> Decision {
    decide_inner(blockmap, primitivemap, acoustics, input, Some(LayerKind::Land), 1.0)
}

/// Decide an idle weight-shift (`wander` layers), played quietly.
pub fn decide_wander(
    blockmap: &[(&'static str, &'static str)],
    primitivemap: &[PrimitiveEntry],
    acoustics: &[AcousticDef],
    input: &StepInput<'_>,
) -> Decision {
    decide_inner(blockmap, primitivemap, acoustics, input, Some(LayerKind::Wander), 0.5)
}

fn decide_inner(
    blockmap: &[(&'static str, &'static str)],
    primitivemap: &[PrimitiveEntry],
    acoustics: &[AcousticDef],
    input: &StepInput<'_>,
    kind: Option<LayerKind>,
    accent: f32,
) -> Decision {
    let mats = resolve_materials(
        blockmap,
        primitivemap,
        input.block,
        input.tag_materials,
        input.sound,
        input.volume,
        input.pitch,
        input.muffled,
    );
    if kind.is_none() && input.swimming {
        // Presence replaces muffled wading steps with its swim_water acoustic.
        return play_material(acoustics, "swim_water", input, LayerKind::Walk, 1.0);
    }
    let Some(mats) = mats else {
        return Decision::Vanilla;
    };
    let mats = mats.trim();
    if mats.eq_ignore_ascii_case("NOT_EMITTER") || mats.eq_ignore_ascii_case("NON_EMITTER") {
        return Decision::Silent;
    }
    if mats.eq_ignore_ascii_case("VANILLA") {
        return Decision::Vanilla;
    }
    if mats.eq_ignore_ascii_case("MESSY_GROUND") {
        // Presence grows a foliage/brush layer over messy ground; without a
        // foliage lookup the honest equivalent is the brush-through layer.
        let mats = "brush";
        return play_material(acoustics, mats, input, kind.unwrap_or(LayerKind::Walk), accent);
    }

    let mut parts = mats.split(',').map(str::trim).filter(|s| !s.is_empty());
    let primary = parts.next().unwrap_or("");
    let mut decision = play_material(acoustics, primary, input, kind.unwrap_or(LayerKind::Walk), accent);
    // Secondary materials (e.g. granite -> "stone,ore") accent the step
    // occasionally, quieter, as in Presence's layered associations.
    if let Decision::Play(layers) = &mut decision {
        let mut rng = Rng::new(input.seed);
        for extra in parts {
            if rng.percent() < 25.0 {
                if let Decision::Play(mut extra_layers) =
                    play_material_inner(acoustics, extra, input, kind.unwrap_or(LayerKind::Walk), 0.45, &mut rng)
                {
                    layers.append(&mut extra_layers);
                }
            }
        }
    }
    decision
}

fn play_material(
    acoustics: &[AcousticDef],
    material: &str,
    input: &StepInput<'_>,
    kind: LayerKind,
    accent: f32,
) -> Decision {
    let mut rng = Rng::new(input.seed ^ 0x51AB);
    play_material_inner(acoustics, material, input, kind, accent, &mut rng)
}

fn play_material_inner(
    acoustics: &[AcousticDef],
    material: &str,
    input: &StepInput<'_>,
    kind: LayerKind,
    accent: f32,
    rng: &mut Rng,
) -> Decision {
    let Some(def) = acoustic(acoustics, material) else {
        return Decision::Vanilla;
    };
    let running = input.speed > 4.5;
    let layers = match kind {
        LayerKind::Land if !def.land.is_empty() => def.land,
        LayerKind::Wander if !def.wander.is_empty() => def.wander,
        LayerKind::Run if !def.run.is_empty() => def.run,
        _ if kind == LayerKind::Walk && running && !def.run.is_empty() => def.run,
        _ => def.walk,
    };
    if layers.is_empty() {
        // Named material with an empty event set: the acoustic is silent.
        return Decision::Silent;
    }
    // Absolute level: undo vanilla's 0.15/0.05 step factor to recover the
    // sound type's own volume, then apply the acoustic's percent roll.
    // Presence plays its samples around full scale, not at vanilla's
    // quietened step level.
    let base_vol = if input.muffled {
        (input.volume / 0.05).clamp(0.2, 2.0)
    } else {
        (input.volume / input.step_factor.max(0.01)).clamp(0.2, 2.0)
    };
    let sneak = if input.sneaking { 0.4 } else { 1.0 };
    let vol_scale = base_vol * sneak * accent;
    let pitch_scale = input.pitch.max(0.01);
    let mut out = Vec::new();
    evaluate(layers, rng, vol_scale, pitch_scale, &mut out);
    if out.is_empty() {
        Decision::Silent
    } else {
        Decision::Play(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static L_STONE: &[Layer] = &[Layer {
        sound: "presencefootsteps:pf_presence.stone.stone_walk",
        vol_min: 90.0,
        vol_max: 100.0,
        pitch_min: 65.0,
        pitch_max: 70.0,
        delay_ticks: 0,
        chance: 100.0,
        group: 0,
    }];
    static L_LAND: &[Layer] = &[Layer {
        sound: "presencefootsteps:pf_presence.stone.stone_run",
        vol_min: 100.0,
        vol_max: 100.0,
        pitch_min: 100.0,
        pitch_max: 100.0,
        delay_ticks: 0,
        chance: 100.0,
        group: 0,
    }];
    static ACOUSTICS: &[AcousticDef] = &[AcousticDef {
        material: "stone",
        walk: L_STONE,
        run: &[],
        wander: &[],
        land: L_LAND,
    }];
    static BLOCKS: &[(&str, &str)] = &[
        ("minecraft:stone", "stone"),
        ("minecraft:air", "NOT_EMITTER"),
        ("minecraft:granite", "stone,ore"),
    ];
    static PRIM: &[PrimitiveEntry] = &[
        PrimitiveEntry { sound: "minecraft:block.stone.step", substrate: None, materials: "stone" },
        PrimitiveEntry { sound: "minecraft:block.stone.step", substrate: Some("1.00_1.50"), materials: "hardmetal" },
    ];

    fn input<'a>(block: Option<&'a str>, sound: &'a str) -> StepInput<'a> {
        StepInput { block, tag_materials: None, sound, volume: 0.15, step_factor: 0.15, pitch: 1.0, muffled: false, sneaking: false, swimming: false, speed: 3.0, seed: 42 }
    }

    #[test]
    fn known_block_uses_its_material() {
        let d = decide(BLOCKS, PRIM, ACOUSTICS, &input(Some("minecraft:stone"), "minecraft:block.stone.step"));
        match d {
            Decision::Play(l) => {
                assert_eq!(l[0].sound, "presencefootsteps:pf_presence.stone.stone_walk");
                assert!((90.0 * 1.0 / 100.0 * 0.9..=1.01).contains(&l[0].volume) || l[0].volume > 0.8);
                assert!(l[0].pitch > 0.6 && l[0].pitch < 0.75);
            }
            other => panic!("expected Play, got {other:?}"),
        }
    }

    #[test]
    fn silent_block_cancels() {
        let d = decide(BLOCKS, PRIM, ACOUSTICS, &input(Some("minecraft:air"), "x"));
        assert_eq!(d, Decision::Silent);
    }

    #[test]
    fn unknown_block_falls_back_to_sound_primitive() {
        let d = decide(BLOCKS, PRIM, ACOUSTICS, &input(Some("mymod:thing"), "minecraft:block.stone.step"));
        assert!(matches!(d, Decision::Play(_)), "{d:?}");
    }

    #[test]
    fn substrate_overrides_base_primitive() {
        // SoundType pitch 1.5 -> event pitch 1.5 (dry), substrate 1.00_1.50.
        let mut i = input(None, "minecraft:block.stone.step");
        i.pitch = 1.5;
        let m = resolve_materials(BLOCKS, PRIM, None, None, "minecraft:block.stone.step", 0.15, 1.5, false);
        assert_eq!(m, Some("hardmetal"));
        let _ = i;
    }

    #[test]
    fn unknown_everything_is_vanilla() {
        let d = decide(BLOCKS, PRIM, ACOUSTICS, &input(Some("mymod:x"), "mymod:nope.step"));
        assert_eq!(d, Decision::Vanilla);
    }

    #[test]
    fn tag_materials_beat_primitive_but_not_exact_block() {
        let mut i = input(Some("mymod:planks"), "minecraft:block.stone.step");
        i.tag_materials = Some("wood");
        let m = resolve_materials(BLOCKS, PRIM, i.block, i.tag_materials, i.sound, 0.15, 1.0, false);
        assert_eq!(m, Some("wood"));
        // Exact blockmap entry still wins over the tag.
        let m = resolve_materials(BLOCKS, PRIM, Some("minecraft:stone"), Some("wood"), "x", 0.15, 1.0, false);
        assert_eq!(m, Some("stone"));
    }

    #[test]
    fn land_uses_land_layers_with_fall_factor() {
        let mut i = input(Some("minecraft:stone"), "minecraft:block.stone.fall");
        i.step_factor = 0.5;
        i.volume = 0.5;
        let d = decide_land(BLOCKS, PRIM, ACOUSTICS, &i);
        match d {
            Decision::Play(l) => {
                assert_eq!(l[0].sound, "presencefootsteps:pf_presence.stone.stone_run");
                assert!((l[0].volume - 1.0).abs() < 0.01, "{}", l[0].volume);
            }
            other => panic!("expected Play, got {other:?}"),
        }
    }

    #[test]
    fn probability_group_plays_exactly_one() {
        static G: &[Layer] = &[
            Layer { sound: "a", vol_min: 100.0, vol_max: 100.0, pitch_min: 100.0, pitch_max: 100.0, delay_ticks: 0, chance: 50.0, group: 7 },
            Layer { sound: "b", vol_min: 100.0, vol_max: 100.0, pitch_min: 100.0, pitch_max: 100.0, delay_ticks: 0, chance: 50.0, group: 7 },
        ];
        let mut out = Vec::new();
        for seed in 0..50u64 {
            out.clear();
            evaluate(G, &mut Rng::new(seed), 1.0, 1.0, &mut out);
            assert_eq!(out.len(), 1, "seed {seed}");
        }
    }
}
