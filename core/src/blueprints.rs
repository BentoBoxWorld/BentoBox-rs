//! Blueprints: the islands a game mode builds, read from Java BentoBox's own files.
//!
//! A blueprint is one JSON document: blocks, the things attached to them (signs, torches)
//! and mobs, each at a place measured from where the blueprint was copied. Java BentoBox
//! saves it as it is in a `.blueprint` file; before 3.14 it zipped it into a `.blu` file.
//! Both are read, and `.blueprint` is what is written. A bundle is a JSON file naming one
//! blueprint for each of the overworld, the nether and the end; a player picks a bundle
//! when they start an island.
//!
//! The files live in the game mode's `blueprints` folder. The game mode's own are written
//! there on first run, and what is in the folder is what is used.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::gamemode::ChestItem;
use crate::items::{bukkit_item_text, entity_id, item_as_bukkit_text, material_id};
use crate::platform::{BlockContents, EntityAt, EntityDetail, WorldAccess};
use crate::types::{BlockPos, BlockSpec, Environment};

/// The bundle used when a player does not choose, as in Java BentoBox.
pub const DEFAULT_BUNDLE: &str = "default";
/// The first line of the sign that marks where players arrive. The sign is not built.
const SPAWN_HERE: &str = "[spawn_here]";
/// The first line of the sign that is given the game mode's welcome text.
const START: &str = "[start]";
/// What Java BentoBox now puts after a blueprint's name to make its file's name.
pub const BLUEPRINT_SUFFIX: &str = ".blueprint";
/// What it put there before 3.14, when the file was a zip.
pub const LEGACY_BLUEPRINT_SUFFIX: &str = ".blu";

/// A mob spawner's settings. Only the mob is used here; the rest is kept so that Java
/// BentoBox can build the spawner from a blueprint saved here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spawner {
    /// Bukkit's name for the mob, e.g. `ZOMBIE`.
    pub spawned_type: String,
    pub delay: i32,
    pub max_nearby_entities: i32,
    pub max_spawn_delay: i32,
    pub min_spawn_delay: i32,
    pub required_player_range: i32,
    pub spawn_range: i32,
}

impl Default for Spawner {
    /// A spawner as the game makes one.
    fn default() -> Self {
        Self {
            spawned_type: String::new(),
            delay: 20,
            max_nearby_entities: 6,
            max_spawn_delay: 800,
            min_spawn_delay: 200,
            required_player_range: 16,
            spawn_range: 4,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

/// One block of a blueprint.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlueprintBlock {
    /// The block and its state, e.g. `minecraft:chest[facing=south]`.
    pub block_data: String,
    /// A sign's front and back text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sign_lines: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sign_lines2: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub glowing_text: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub glowing_text2: bool,
    /// A container's items by slot, each as Bukkit writes an item stack.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub inventory: BTreeMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creature_spawner: Option<Spawner>,
}

impl BlueprintBlock {
    /// A block with nothing in it or on it.
    pub fn plain(block_data: &str) -> Self {
        Self { block_data: block_data.to_string(), ..Default::default() }
    }

    /// A block as it stands in a world: its state, and what the world says it holds.
    pub fn of(block_data: String, contents: &BlockContents) -> Self {
        let mut block = Self { block_data, ..Default::default() };
        if let Some(sign) = &contents.sign {
            (block.sign_lines, block.sign_lines2) = (sign.front.clone(), sign.back.clone());
            (block.glowing_text, block.glowing_text2) = sign.glowing;
        }
        for item in contents.items.iter().flatten() {
            block.inventory.insert(item.slot.to_string(), serde_json::Value::String(item_as_bukkit_text(item)));
        }
        if let Some(mob) = &contents.spawner {
            block.creature_spawner = Some(Spawner { spawned_type: bukkit_name(mob), ..Default::default() });
        }
        block
    }
}

/// Bukkit's name for a thing from its id: `minecraft:iron_golem` to `IRON_GOLEM`.
pub fn bukkit_name(id: &str) -> String {
    id.rsplit(':').next().unwrap_or(id).to_ascii_uppercase()
}

fn is_nothing(value: &f64) -> bool {
    *value == 0.0
}

/// One mob or other entity of a blueprint, in the fields Java BentoBox's own
/// `BlueprintEntity` has. Those it has that are not here (a horse's style and saddle,
/// what an item frame holds, a painting's picture, display entities) are not kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlueprintEntity {
    /// Bukkit's name for the kind of mob, e.g. `COW`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The name it was given, with legacy `§` codes for its colours and styles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    /// False for a baby; adults leave it out, as most mobs are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adult: Option<bool>,
    /// Bukkit's name for a sheep's or a shulker's dye colour, e.g. `LIGHT_BLUE`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tamed: Option<bool>,
    /// A villager's work by Bukkit's name, e.g. `FARMER`, its level and its experience.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profession: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub experience: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glowing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gravity: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual_fire: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub silent: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invulnerable: Option<bool>,
    #[serde(skip_serializing_if = "is_zero")]
    pub fire_ticks: i32,
    /// How far up its block it is, so that a boat floats and a mob stands on a slab.
    #[serde(skip_serializing_if = "is_nothing")]
    pub y: f64,
    /// The way an item frame or a painting faces by Bukkit's name, e.g. `NORTH`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facing: Option<String>,
}

/// The kinds that hang on a block or place themselves, which are not lifted in their
/// block when they are pasted.
fn stays_put(kind: &str) -> bool {
    kind.contains("item_frame") || kind.contains("painting") || kind.ends_with("_display") || kind.contains("leash_knot")
}

impl BlueprintEntity {
    /// An entity as it stands in a world.
    pub fn of(entity: &EntityAt) -> Self {
        let detail = &entity.detail;
        let upper = |name: &Option<String>| name.as_deref().map(bukkit_name);
        let lifted = if stays_put(&entity.kind) { 0.0 } else { entity.at[1] - entity.at[1].floor() };
        Self {
            kind: bukkit_name(&entity.kind),
            custom_name: entity.name.clone(),
            // Only babies are marked, as in Java BentoBox.
            adult: detail.adult.filter(|adult| !adult),
            color: upper(&detail.color),
            tamed: detail.tamed,
            profession: upper(&detail.profession),
            level: detail.level,
            experience: detail.experience,
            glowing: detail.glowing,
            gravity: detail.gravity,
            visual_fire: detail.visual_fire,
            silent: detail.silent,
            invulnerable: detail.invulnerable,
            fire_ticks: detail.fire_ticks,
            y: lifted,
            facing: upper(&detail.facing),
        }
    }

    /// What to make the entity once it has been made: the opposite of [`of`](Self::of).
    pub fn detail(&self) -> EntityDetail {
        let lower = |name: &Option<String>| name.as_deref().map(|name| name.trim().to_ascii_lowercase());
        EntityDetail {
            adult: self.adult,
            color: lower(&self.color),
            tamed: self.tamed,
            profession: lower(&self.profession),
            level: self.level,
            experience: self.experience,
            glowing: self.glowing,
            gravity: self.gravity,
            visual_fire: self.visual_fire,
            silent: self.silent,
            invulnerable: self.invulnerable,
            fire_ticks: self.fire_ticks,
            facing: lower(&self.facing),
        }
    }
}

type Placed<T> = Vec<([f64; 3], T)>;

/// Reads a list of placed things. Java writes one with nothing in it as `{}`, not `[]`.
fn placed<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(from: D) -> Result<Placed<T>, D::Error> {
    match serde_json::Value::deserialize(from)? {
        serde_json::Value::Object(map) if map.is_empty() => Ok(Vec::new()),
        other => serde_json::from_value(other).map_err(serde::de::Error::custom),
    }
}

/// An island's blocks, as copied from a world.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Blueprint {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub description: Vec<String>,
    /// Blocks that hang on others, built after them.
    #[serde(deserialize_with = "placed")]
    pub attached: Placed<BlueprintBlock>,
    #[serde(deserialize_with = "placed")]
    pub entities: Placed<Vec<BlueprintEntity>>,
    #[serde(deserialize_with = "placed")]
    pub blocks: Placed<BlueprintBlock>,
    /// How many blocks the copied box was along each side.
    #[serde(skip_serializing_if = "is_zero")]
    pub x_size: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub y_size: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub z_size: i32,
    /// The block that goes at the island's centre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bedrock: Option<[f64; 3]>,
    /// Java BentoBox's compact form: the block at every place from `fill_min` to
    /// `fill_max` that `blocks` does not name. It is spread out into `blocks` on reading
    /// and never written.
    #[serde(skip_serializing)]
    pub(crate) fill: Option<BlueprintBlock>,
    #[serde(skip_serializing)]
    pub(crate) fill_min: Option<[f64; 3]>,
    #[serde(skip_serializing)]
    pub(crate) fill_max: Option<[f64; 3]>,
}

/// What a paste did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pasted {
    pub blocks: usize,
    /// Where the `[spawn_here]` sign said players arrive.
    pub spawn_point: Option<[f64; 3]>,
    /// What could not be built, for the log.
    pub problems: Vec<String>,
}

/// Who a blueprint is pasted for.
#[derive(Clone, Debug, Default)]
pub struct PasteFor {
    /// The island owner's name, which replaces `[name]` in sign text and mob names.
    pub owner: String,
    /// The four lines for the `[start]` sign, in the owner's language.
    pub welcome: [String; 4],
}

fn block_at(origin: BlockPos, offset: [f64; 3]) -> BlockPos {
    BlockPos::new(origin.x + offset[0].floor() as i32, origin.y + offset[1].floor() as i32, origin.z + offset[2].floor() as i32)
}

/// Names of blocks from Minecraft versions before the files were last saved.
fn current_name(name: &str) -> &str {
    match name {
        "minecraft:sign" => "minecraft:oak_sign",
        "minecraft:wall_sign" => "minecraft:oak_wall_sign",
        "minecraft:grass_path" => "minecraft:dirt_path",
        "minecraft:grass" => "minecraft:short_grass",
        "minecraft:chain" => "minecraft:iron_chain",
        other => other,
    }
}

impl Blueprint {
    /// Reads a blueprint file: the blueprint's JSON, or a zip with that as its one entry.
    pub fn read(file: &[u8]) -> Result<Self, String> {
        let zipped = file.starts_with(b"PK");
        let json = if zipped { unzip_first(file)? } else { file.to_vec() };
        let mut blueprint: Self = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
        blueprint.spread_fill();
        Ok(blueprint)
    }

    /// The blueprint as Java BentoBox saves one in a `.blueprint` file.
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Puts the fill block at every place in its box that has no block of its own.
    fn spread_fill(&mut self) {
        let (Some(fill), Some(min), Some(max)) = (self.fill.take(), self.fill_min.take(), self.fill_max.take()) else { return };
        let key = |at: &[f64; 3]| [at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32];
        let named: std::collections::HashSet<[i32; 3]> = self.blocks.iter().map(|(at, _)| key(at)).collect();
        let (min, max) = (key(&min), key(&max));
        for y in min[1]..=max[1] {
            for x in min[0]..=max[0] {
                for z in min[2]..=max[2] {
                    if !named.contains(&[x, y, z]) {
                        self.blocks.push(([f64::from(x), f64::from(y), f64::from(z)], fill.clone()));
                    }
                }
            }
        }
    }

    /// The lowest and highest corners of everything in the blueprint, measured as its
    /// places are. `None` if it is empty.
    pub fn bounds(&self) -> Option<([i32; 3], [i32; 3])> {
        let places = self.blocks.iter().map(|(at, _)| *at).chain(self.attached.iter().map(|(at, _)| *at)).chain(self.entities.iter().map(|(at, _)| *at));
        places.map(|at| [at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32]).fold(None, |bounds, at| {
            let (min, max) = bounds.unwrap_or((at, at));
            Some((std::array::from_fn(|i| min[i].min(at[i])), std::array::from_fn(|i| max[i].max(at[i]))))
        })
    }

    fn offset(&self) -> [f64; 3] {
        self.bedrock.unwrap_or_default()
    }

    /// Where the blueprint's own zero goes when its bedrock goes at `center`.
    fn origin(&self, center: BlockPos) -> BlockPos {
        let off = self.offset();
        BlockPos::new(center.x - off[0].floor() as i32, center.y - off[1].floor() as i32, center.z - off[2].floor() as i32)
    }

    /// The chunks the blueprint covers when pasted at `center`, lowest and highest.
    pub fn chunks(&self, center: BlockPos) -> ((i32, i32), (i32, i32)) {
        let (min, max) = self.chunks_from(self.origin(center));
        let chunk = (center.x >> 4, center.z >> 4);
        ((min.0.min(chunk.0), min.1.min(chunk.1)), (max.0.max(chunk.0), max.1.max(chunk.1)))
    }

    /// The chunks the blueprint covers when its own zero goes at `origin`.
    pub fn chunks_from(&self, origin: BlockPos) -> ((i32, i32), (i32, i32)) {
        let (min, max) = self.bounds().unwrap_or_default();
        let (min, max) = (block_at(origin, min.map(f64::from)), block_at(origin, max.map(f64::from)));
        ((min.x >> 4, min.z >> 4), (max.x >> 4, max.z >> 4))
    }

    /// Builds the blueprint with its bedrock at `center`. The chunks it covers must be
    /// loaded: see [`chunks`](Self::chunks).
    pub async fn paste<W: WorldAccess>(&self, world: &W, center: BlockPos, who: &PasteFor) -> Pasted {
        self.paste_from(world, self.origin(center), Some(who)).await
    }

    /// Builds the blueprint as it was copied, with its own zero at `origin`, for an admin
    /// to work on: the `[spawn_here]` and `[start]` signs are built as they are. The
    /// chunks it covers must be loaded: see [`chunks_from`](Self::chunks_from).
    pub async fn paste_as_copied<W: WorldAccess>(&self, world: &W, origin: BlockPos) -> Pasted {
        self.paste_from(world, origin, None).await
    }

    async fn paste_from<W: WorldAccess>(&self, world: &W, origin: BlockPos, who: Option<&PasteFor>) -> Pasted {
        let nobody = PasteFor { owner: "[name]".into(), welcome: Default::default() };
        let (who, as_copied) = (who.unwrap_or(&nobody), who.is_none());
        let mut pasted = Pasted::default();
        // Portal blocks go last: a portal block vanishes when a block is put beside it
        // while its frame and the rest of the portal are not all there.
        let is_portal = |block: &BlueprintBlock| block.block_data.starts_with("minecraft:nether_portal");
        let all = || self.blocks.iter().chain(&self.attached);
        let in_order = all().filter(|(_, block)| !is_portal(block)).chain(all().filter(|(_, block)| is_portal(block)));
        for (at, block) in in_order {
            let pos = block_at(origin, *at);
            let first = block.sign_lines.first().map_or("", String::as_str);
            if first.eq_ignore_ascii_case(SPAWN_HERE) && !as_copied {
                // The sign only marks the spot.
                let _ = world.place_block(pos, "minecraft:air").await;
                pasted.spawn_point = Some([f64::from(pos.x) + 0.5, f64::from(pos.y), f64::from(pos.z) + 0.5]);
                continue;
            }
            if let Err(problem) = Self::build(world, pos, block).await {
                pasted.problems.push(problem);
                continue;
            }
            pasted.blocks += 1;
            if !block.sign_lines.is_empty() || !block.sign_lines2.is_empty() {
                let named = |line: &String| line.replace("[name]", &who.owner);
                let welcome = first.eq_ignore_ascii_case(START) && !as_copied;
                let front: Vec<String> = if welcome { who.welcome.iter().map(named).collect() } else { block.sign_lines.iter().map(named).collect() };
                let back: Vec<String> = block.sign_lines2.iter().map(named).collect();
                world.set_sign(pos, &front, &back, (block.glowing_text, block.glowing_text2));
            }
            let (items, unread) = Self::items(block);
            if unread > 0 {
                pasted.problems.push(format!("{unread} items in the {} at {},{},{} could not be read", block.block_data, at[0], at[1], at[2]));
            }
            if !items.is_empty() {
                world.fill_container(pos, &items).await;
            }
            if let Some(spawner) = &block.creature_spawner {
                world.set_spawner(pos, &entity_id(&spawner.spawned_type));
            }
        }
        for (at, entities) in &self.entities {
            let pos = block_at(origin, *at);
            for entity in entities {
                let name = entity.custom_name.as_ref().map(|name| name.replace("[name]", &who.owner));
                let kind = entity_id(&entity.kind);
                // In the middle of its block, as high in it as it was copied.
                let lift = if stays_put(&kind) { 0.0 } else { entity.y.clamp(0.0, 1.0) };
                let spot = [f64::from(pos.x) + 0.5, f64::from(pos.y) + lift, f64::from(pos.z) + 0.5];
                if !world.spawn_entity_with(spot, &kind, name.as_deref(), &entity.detail()).await {
                    pasted.problems.push(format!("the server could not make a {}", entity.kind));
                }
            }
        }
        pasted
    }

    /// Sets one block: as written, or under its present name, or failing that without
    /// its state.
    async fn build<W: WorldAccess>(world: &W, pos: BlockPos, block: &BlueprintBlock) -> Result<(), String> {
        let mut spec = BlockSpec::parse(&block.block_data);
        spec.name = current_name(&spec.name).to_string();
        if world.place_block(pos, &spec.id()).await.is_ok() {
            return Ok(());
        }
        world.place_block(pos, &spec.name).await.map_err(|_| format!("unknown block {}", block.block_data))
    }

    /// The items in a container block, and how many could not be read.
    pub fn items(block: &BlueprintBlock) -> (Vec<ChestItem>, usize) {
        let mut items = Vec::new();
        let mut unread = 0;
        for (slot, stack) in &block.inventory {
            let read = stack.as_str().and_then(bukkit_item_text).zip(slot.parse::<u32>().ok());
            match read {
                Some(((item, _), slot)) => items.push(ChestItem { slot, ..item }),
                None => unread += 1,
            }
        }
        (items, unread)
    }
}

/// A choice of island: one blueprint for each world it is built in.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlueprintBundle {
    pub unique_id: String,
    /// Bukkit's name for the item shown in the panel, e.g. `GRASS_BLOCK`.
    pub icon: String,
    pub display_name: String,
    pub description: Vec<String>,
    /// Whether choosing it needs the permission `island.create.<unique id>`.
    pub require_permission: bool,
    /// Blueprint names by `NORMAL`, `NETHER` and `THE_END`.
    pub blueprints: BTreeMap<String, String>,
    /// Where it goes in the panel.
    pub slot: i32,
}

impl BlueprintBundle {
    /// The item shown for the bundle, as an id.
    pub fn icon_id(&self) -> String {
        if self.icon.is_empty() { "minecraft:paper".into() } else { material_id(&self.icon) }
    }
}

/// A game mode's blueprints and bundles.
#[derive(Clone, Debug, Default)]
pub struct Blueprints {
    blueprints: BTreeMap<String, Arc<Blueprint>>,
    bundles: BTreeMap<String, BlueprintBundle>,
    /// Problems found while loading that an admin should see in the log.
    pub warnings: Vec<String>,
}

impl Blueprints {
    /// Loads the files in `dir`, first writing the game mode's own there if the folder
    /// does not exist. With no folder, the game mode's own are used as they are.
    pub fn load(dir: Option<&Path>, shipped: &[(&str, &[u8])]) -> Self {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut out = Self::default();
        match dir {
            Some(dir) => {
                if !dir.exists() && std::fs::create_dir_all(dir).is_ok() {
                    for (name, contents) in shipped {
                        if let Err(error) = std::fs::write(dir.join(name), contents) {
                            out.warnings.push(format!("blueprints: could not write {name}: {error}"));
                        }
                    }
                }
                let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
                for entry in entries {
                    let path = entry.path();
                    if let (Some(name), Ok(contents)) = (path.file_name().and_then(|n| n.to_str()), std::fs::read(&path)) {
                        files.push((name.to_string(), contents));
                    }
                }
                files.sort();
            }
            None => files = shipped.iter().map(|(name, contents)| (name.to_string(), contents.to_vec())).collect(),
        }
        // A blueprint saved both ways is read from its `.blueprint` file, as Java does.
        files.sort_by_key(|(file, _)| file.ends_with(BLUEPRINT_SUFFIX));
        for (file, contents) in &files {
            if let Some(name) = file.strip_suffix(BLUEPRINT_SUFFIX).or_else(|| file.strip_suffix(LEGACY_BLUEPRINT_SUFFIX)) {
                match Blueprint::read(contents) {
                    Ok(mut blueprint) => {
                        // The file's name is the one bundles use.
                        blueprint.name = name.to_string();
                        out.blueprints.insert(name.to_string(), Arc::new(blueprint));
                    }
                    Err(error) => out.warnings.push(format!("blueprints/{file}: {error}")),
                }
            } else if file.ends_with(".json") {
                match serde_json::from_slice::<BlueprintBundle>(contents) {
                    Ok(bundle) if !bundle.unique_id.is_empty() => {
                        out.bundles.insert(bundle.unique_id.clone(), bundle);
                    }
                    Ok(_) => out.warnings.push(format!("blueprints/{file}: the bundle has no uniqueId")),
                    Err(error) => out.warnings.push(format!("blueprints/{file}: {error}")),
                }
            }
        }
        for bundle in out.bundles.values() {
            for (environment, name) in &bundle.blueprints {
                if !out.blueprints.contains_key(name) {
                    out.warnings.push(format!("blueprints: bundle {} names {name} for {environment}, which is not there", bundle.unique_id));
                }
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.bundles.is_empty()
    }

    /// A blueprint by the name of its file.
    pub fn named(&self, name: &str) -> Option<Arc<Blueprint>> {
        self.blueprints.get(name).cloned()
    }

    /// The bundles in the order the panel shows them.
    pub fn bundles(&self) -> Vec<&BlueprintBundle> {
        let mut bundles: Vec<&BlueprintBundle> = self.bundles.values().collect();
        bundles.sort_by_key(|bundle| (bundle.slot, bundle.unique_id.clone()));
        bundles
    }

    /// A bundle by id, ignoring case.
    pub fn bundle(&self, id: &str) -> Option<&BlueprintBundle> {
        self.bundles.values().find(|bundle| bundle.unique_id.eq_ignore_ascii_case(id))
    }

    /// The bundle used when a player does not choose: `default`, or the first there is.
    pub fn default_bundle(&self) -> Option<&BlueprintBundle> {
        self.bundle(DEFAULT_BUNDLE).or_else(|| self.bundles().into_iter().next())
    }

    /// The blueprint a bundle builds in one of its worlds.
    pub fn blueprint(&self, bundle: &str, environment: Environment) -> Option<Arc<Blueprint>> {
        let name = self.bundle(bundle)?.blueprints.get(environment.id())?;
        self.blueprints.get(name).cloned()
    }
}

fn le(bytes: &[u8], at: usize, len: usize) -> Result<usize, String> {
    let slice = bytes.get(at..at + len).ok_or("the file is cut short")?;
    Ok(slice.iter().rev().fold(0usize, |n, byte| (n << 8) | usize::from(*byte)))
}

/// The contents of the first entry in a zip file.
fn unzip_first(file: &[u8]) -> Result<Vec<u8>, String> {
    const END: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    let end = file.windows(4).rposition(|window| window == END).ok_or("not a zip file")?;
    let directory = le(file, end + 16, 4)?;
    if le(file, directory, 4)? != 0x0201_4b50 {
        return Err("the zip file has no entries".into());
    }
    let (method, packed, local) = (le(file, directory + 10, 2)?, le(file, directory + 20, 4)?, le(file, directory + 42, 4)?);
    let data = local + 30 + le(file, local + 26, 2)? + le(file, local + 28, 2)?;
    let bytes = file.get(data..data + packed).ok_or("the file is cut short")?;
    match method {
        0 => Ok(bytes.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec(bytes).map_err(|e| format!("cannot unpack: {e}")),
        other => Err(format!("zip method {other} is not supported")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_blocks_are_pasted_after_their_frame() {
        let world = crate::testing::FakeWorld::default();
        world.loaded.borrow_mut().push((0, 0));
        // The portal block comes first in the file, as it can in one made by Java.
        let blueprint = Blueprint {
            blocks: vec![
                ([1.0, 1.0, 1.0], BlueprintBlock::plain("minecraft:nether_portal[axis=x]")),
                ([1.0, 0.0, 1.0], BlueprintBlock::plain("minecraft:obsidian")),
                ([2.0, 1.0, 1.0], BlueprintBlock::plain("minecraft:obsidian")),
            ],
            ..Default::default()
        };
        let pasted = crate::testing::block_on(blueprint.paste_as_copied(&world, BlockPos::new(0, 64, 0)));
        assert_eq!(pasted.blocks, 3);
        assert_eq!(world.blocks.borrow().get(&BlockPos::new(1, 65, 1)).map(String::as_str), Some("minecraft:nether_portal[axis=x]"));
    }

    #[test]
    fn a_blueprint_in_plain_json_with_a_fill_block_is_read_and_written_back() {
        // As Java saves a box copied with its air: the air is named once.
        let json = r#"{"name":"box","attached":{},"entities":{},
            "blocks":[[[0.0,0.0,0.0],{"blockData":"minecraft:bedrock"}],[[1.0,0.0,0.0],{"blockData":"minecraft:chest","inventory":{"4":"is:\n  type: ICE\n"}}]],
            "xSize":2,"ySize":2,"zSize":1,"bedrock":[0.0,0.0,0.0],
            "fill":{"blockData":"minecraft:air"},"fillMin":[0.0,0.0,0.0],"fillMax":[1.0,1.0,0.0]}"#;
        let blueprint = Blueprint::read(json.as_bytes()).unwrap();
        let blocks: Vec<([f64; 3], &str)> = blueprint.blocks.iter().map(|(at, block)| (*at, block.block_data.as_str())).collect();
        assert_eq!(
            blocks,
            [
                ([0.0, 0.0, 0.0], "minecraft:bedrock"),
                ([1.0, 0.0, 0.0], "minecraft:chest"),
                ([0.0, 1.0, 0.0], "minecraft:air"),
                ([1.0, 1.0, 0.0], "minecraft:air")
            ]
        );
        assert_eq!(blueprint.bounds(), Some(([0, 0, 0], [1, 1, 0])));
        // What is written is read back the same, and says nothing that is not so.
        let written = String::from_utf8(blueprint.to_json()).unwrap();
        assert_eq!(Blueprint::read(written.as_bytes()).unwrap(), blueprint);
        assert!(!written.contains("fill") && !written.contains("signLines") && !written.contains("creatureSpawner"), "{written}");
        assert!(written.contains(r#""attached":[]"#) && written.contains(r#"[[1.0,0.0,0.0],{"blockData":"minecraft:chest","inventory":{"4":"#), "{written}");
    }

    #[test]
    fn a_blueprint_saved_both_ways_is_read_from_its_plain_file() {
        let dir = std::env::temp_dir().join(format!("bentobox-core-test-{}-blueprints", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let named = |block: &str| Blueprint { blocks: vec![([0.0; 3], BlueprintBlock::plain(block))], ..Default::default() }.to_json();
        std::fs::write(dir.join("a.blueprint"), named("minecraft:stone")).unwrap();
        std::fs::write(dir.join("a.blu"), named("minecraft:dirt")).unwrap();
        std::fs::write(dir.join("b.blu"), named("minecraft:sand")).unwrap();
        let blueprints = Blueprints::load(Some(&dir), &[]);
        let first = |name: &str| blueprints.named(name).map(|blueprint| blueprint.blocks[0].1.block_data.clone());
        assert_eq!((first("a").as_deref(), first("b").as_deref()), (Some("minecraft:stone"), Some("minecraft:sand")));
        assert_eq!(blueprints.warnings, Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
