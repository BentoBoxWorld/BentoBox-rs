//! Blueprints: the islands a game mode builds, read from Java BentoBox's own files.
//!
//! A `.blu` file is a zip holding one JSON document: blocks, the things attached to them
//! (signs, torches) and mobs, each at a place measured from where the blueprint was
//! copied. A bundle is a JSON file naming one blueprint for each of the overworld, the
//! nether and the end; a player picks a bundle when they start an island.
//!
//! The files live in the game mode's `blueprints` folder. The game mode's own are written
//! there on first run, and what is in the folder is what is used.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;

use crate::gamemode::ChestItem;
use crate::items::{bukkit_item_text, entity_id, material_id};
use crate::platform::WorldAccess;
use crate::types::{BlockPos, BlockSpec, Environment};

/// The bundle used when a player does not choose, as in Java BentoBox.
pub const DEFAULT_BUNDLE: &str = "default";
/// The first line of the sign that marks where players arrive. The sign is not built.
const SPAWN_HERE: &str = "[spawn_here]";
/// The first line of the sign that is given the game mode's welcome text.
const START: &str = "[start]";

/// A mob spawner's settings.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spawner {
    pub spawned_type: String,
}

/// One block of a blueprint.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlueprintBlock {
    /// The block and its state, e.g. `minecraft:chest[facing=south]`.
    pub block_data: String,
    /// A sign's front and back text.
    pub sign_lines: Vec<String>,
    pub sign_lines2: Vec<String>,
    pub glowing_text: bool,
    pub glowing_text2: bool,
    /// A container's items by slot, each as Bukkit writes an item stack.
    pub inventory: BTreeMap<String, serde_json::Value>,
    pub creature_spawner: Option<Spawner>,
}

/// One mob of a blueprint.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlueprintEntity {
    /// Bukkit's name for the kind of mob, e.g. `COW`.
    #[serde(rename = "type")]
    pub kind: String,
    pub custom_name: Option<String>,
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
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Blueprint {
    pub name: String,
    pub display_name: Option<String>,
    pub icon: Option<String>,
    pub description: Vec<String>,
    #[serde(deserialize_with = "placed")]
    pub blocks: Placed<BlueprintBlock>,
    /// Blocks that hang on others, built after them.
    #[serde(deserialize_with = "placed")]
    pub attached: Placed<BlueprintBlock>,
    #[serde(deserialize_with = "placed")]
    pub entities: Placed<Vec<BlueprintEntity>>,
    /// The block that goes at the island's centre.
    pub bedrock: Option<[f64; 3]>,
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
    /// Reads a `.blu` file: a zip with the blueprint's JSON as its one entry.
    pub fn read(file: &[u8]) -> Result<Self, String> {
        let json = unzip_first(file)?;
        serde_json::from_slice(&json).map_err(|e| e.to_string())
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
        let origin = self.origin(center);
        let places = self.blocks.iter().map(|(at, _)| *at).chain(self.attached.iter().map(|(at, _)| *at)).chain(self.entities.iter().map(|(at, _)| *at));
        let mut range = ((center.x >> 4, center.z >> 4), (center.x >> 4, center.z >> 4));
        for at in places {
            let pos = block_at(origin, at);
            let chunk = (pos.x >> 4, pos.z >> 4);
            range = ((range.0.0.min(chunk.0), range.0.1.min(chunk.1)), (range.1.0.max(chunk.0), range.1.1.max(chunk.1)));
        }
        range
    }

    /// Builds the blueprint with its bedrock at `center`. The chunks it covers must be
    /// loaded: see [`chunks`](Self::chunks).
    pub async fn paste<W: WorldAccess>(&self, world: &W, center: BlockPos, who: &PasteFor) -> Pasted {
        let origin = self.origin(center);
        let mut pasted = Pasted::default();
        for (at, block) in self.blocks.iter().chain(&self.attached) {
            let pos = block_at(origin, *at);
            let first = block.sign_lines.first().map_or("", String::as_str);
            if first.eq_ignore_ascii_case(SPAWN_HERE) {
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
                let front: Vec<String> =
                    if first.eq_ignore_ascii_case(START) { who.welcome.iter().map(named).collect() } else { block.sign_lines.iter().map(named).collect() };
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
            let spot = [f64::from(pos.x) + 0.5, f64::from(pos.y), f64::from(pos.z) + 0.5];
            for entity in entities {
                let name = entity.custom_name.as_ref().map(|name| name.replace("[name]", &who.owner));
                if !world.spawn_entity(spot, &entity_id(&entity.kind), name.as_deref()).await {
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
    fn items(block: &BlueprintBlock) -> (Vec<ChestItem>, usize) {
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
        for (file, contents) in &files {
            if let Some(name) = file.strip_suffix(".blu") {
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
