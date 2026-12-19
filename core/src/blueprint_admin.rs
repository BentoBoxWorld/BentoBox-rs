//! The admin blueprint commands, as in Java BentoBox: mark a box with `pos1` and `pos2`,
//! `copy` it to a clipboard, `paste` it somewhere, `save` it to the game mode's
//! `blueprints` folder and `load` it back.
//!
//! Each admin has one clipboard, kept until they leave the server. A saved blueprint is
//! offered to players once a bundle names it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::BentoBox;
use crate::blueprints::{BLUEPRINT_SUFFIX, Blueprint, BlueprintBlock, BlueprintEntity, LEGACY_BLUEPRINT_SUFFIX};
use crate::commands::{CommandCall, Fail};
use crate::gamemode::GameMode;
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::types::{BlockPos, BlockSpec, PlayerId};

/// How many places a copy reads in one tick.
const COPY_BLOCKS_PER_TICK: u64 = 1000;
/// How long a copy or paste waits for chunks to load.
const MAX_CHUNK_WAIT_TICKS: u32 = 200;
const AIR: &str = "minecraft:air";
/// How far away the block that `origin` takes can be, as in Java BentoBox.
const ORIGIN_REACH: f64 = 20.0;

/// One of the blueprint commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlueprintCommand {
    /// The bare `blueprint` command.
    Group,
    Pos1,
    Pos2,
    Origin,
    Copy,
    Paste,
    Save,
    Load,
    List,
    Delete,
    Rename,
}

/// What an admin has marked and copied.
#[derive(Clone, Debug, Default)]
pub(crate) struct Clipboard {
    /// The world the corners are in.
    world: String,
    pos1: Option<BlockPos>,
    pos2: Option<BlockPos>,
    /// The place the copy is measured from. A paste puts it where the admin stands.
    origin: Option<BlockPos>,
    blueprint: Option<Arc<Blueprint>>,
    copying: bool,
}

type Chunks = ((i32, i32), (i32, i32));

/// A copy in progress.
struct CopyJob {
    player: PlayerId,
    world: String,
    min: BlockPos,
    max: BlockPos,
    origin: BlockPos,
    air: bool,
    no_water: bool,
    /// How many places have been read.
    done: u64,
    /// How many of them were copied.
    count: u64,
    percent: u64,
    waited: u32,
    mobs: HashMap<BlockPos, Vec<BlueprintEntity>>,
    blueprint: Blueprint,
}

impl CopyJob {
    fn chunks(&self) -> Chunks {
        ((self.min.x >> 4, self.min.z >> 4), (self.max.x >> 4, self.max.z >> 4))
    }

    fn sides(&self) -> [u64; 3] {
        [self.max.x - self.min.x, self.max.y - self.min.y, self.max.z - self.min.z].map(|side| side as u64 + 1)
    }

    fn total(&self) -> u64 {
        self.sides().iter().product()
    }

    /// The place read after `done` others: layer by layer from the bottom, as Java copies.
    fn place(&self, done: u64) -> BlockPos {
        let [x_side, _, z_side] = self.sides();
        let (y, rest) = (done / (x_side * z_side), done % (x_side * z_side));
        BlockPos::new(self.min.x + (rest / z_side) as i32, self.min.y + y as i32, self.min.z + (rest % z_side) as i32)
    }
}

/// True for blocks that hang on others. A blueprint keeps them apart so that they are
/// built last.
fn hangs_on_others(name: &str) -> bool {
    ["sign", "torch", "ladder", "button", "lever", "tripwire_hook", "banner"].iter().any(|kind| name.ends_with(kind))
}

fn block_of(position: [f64; 3]) -> BlockPos {
    BlockPos::new(position[0].floor() as i32, position[1].floor() as i32, position[2].floor() as i32)
}

fn xyz(pos: BlockPos) -> String {
    format!("{},{},{}", pos.x, pos.y, pos.z)
}

/// A name that is safe as a file's, as Java BentoBox's `Util.sanitizeInput` makes one.
fn sanitize(name: &str) -> String {
    name.chars().map(|c| if c.is_whitespace() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect::<String>().to_lowercase()
}

impl<G: GameMode> BentoBox<G> {
    /// The folder the game mode's blueprints and bundles are in.
    fn blueprints_dir(&self) -> PathBuf {
        self.env.data_dir.join(self.game_mode.name().to_lowercase()).join("blueprints")
    }

    fn blueprint_paths(&self, name: &str) -> [PathBuf; 2] {
        let dir = self.blueprints_dir();
        [dir.join(format!("{name}{BLUEPRINT_SUFFIX}")), dir.join(format!("{name}{LEGACY_BLUEPRINT_SUFFIX}"))]
    }

    fn blueprint_exists(&self, name: &str) -> bool {
        self.blueprint_paths(name).iter().any(|path| path.is_file())
    }

    /// The names of the blueprints in the folder, in order.
    pub(crate) fn blueprint_files(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.blueprints_dir()).into_iter().flatten().flatten();
        let name = |file: String| file.strip_suffix(BLUEPRINT_SUFFIX).or_else(|| file.strip_suffix(LEGACY_BLUEPRINT_SUFFIX)).map(str::to_string);
        let mut names: Vec<String> = entries.filter_map(|entry| entry.file_name().into_string().ok()).filter_map(name).collect();
        names.sort();
        names.dedup();
        names
    }

    /// Reads a blueprint from the folder: its `.blueprint` file, or failing that its `.blu`.
    fn read_blueprint_file(&self, name: &str) -> Result<Blueprint, String> {
        let path = self.blueprint_paths(name).into_iter().find(|path| path.is_file()).ok_or("no such file")?;
        let mut blueprint = Blueprint::read(&std::fs::read(path).map_err(|e| e.to_string())?)?;
        blueprint.name = name.to_string();
        Ok(blueprint)
    }

    fn write_blueprint_file(&self, blueprint: &Blueprint) -> Result<(), String> {
        let dir = self.blueprints_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{}{BLUEPRINT_SUFFIX}", blueprint.name)), blueprint.to_json()).map_err(|e| e.to_string())
    }

    /// Reads the folder again so that island creation sees what was saved or deleted.
    fn reload_blueprints<P: Platform>(&self, platform: &P) {
        self.blueprints.set(Self::read_blueprints(&self.env, &self.game_mode));
        for warning in &self.blueprints.warnings {
            platform.log(true, &format!("{}: {warning}", self.game_mode.name()));
        }
    }

    fn clipboard(&self, id: &PlayerId) -> Clipboard {
        self.clipboards.lock().unwrap().get(id).cloned().unwrap_or_default()
    }

    fn change_clipboard(&self, id: &PlayerId, change: impl FnOnce(&mut Clipboard)) {
        change(self.clipboards.lock().unwrap().entry(id.clone()).or_default());
    }

    pub(crate) async fn admin_blueprint<P: Platform, U: PlayerHandle>(
        self: &Arc<Self>,
        call: CommandCall<'_, P, U>,
        command: BlueprintCommand,
    ) -> Result<(), Fail> {
        match command {
            // Java opens the bundle manager here; until there is one, say what there is.
            BlueprintCommand::Group => Err(Fail::Usage),
            BlueprintCommand::Pos1 => self.blueprint_corner(call, true),
            BlueprintCommand::Pos2 => self.blueprint_corner(call, false),
            BlueprintCommand::Origin => self.blueprint_origin(call),
            BlueprintCommand::Copy => self.blueprint_copy(call),
            BlueprintCommand::Paste => self.blueprint_paste(call),
            BlueprintCommand::Save => self.blueprint_save(call),
            BlueprintCommand::Load => self.blueprint_load(call),
            BlueprintCommand::List => self.blueprint_list(call),
            BlueprintCommand::Delete => self.blueprint_delete(call),
            BlueprintCommand::Rename => self.blueprint_rename(call),
        }
    }

    /// `pos1` and `pos2`: the admin's place becomes a corner of the box to copy.
    fn blueprint_corner<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>, first: bool) -> Result<(), Fail> {
        let (here, world) = (block_of(call.user.position()), call.user.world());
        let mut clipboard = self.clipboard(&call.user.id());
        if clipboard.world != world {
            // A box cannot have its corners in two worlds.
            (clipboard.pos1, clipboard.pos2) = (None, None);
            clipboard.world = world;
        }
        let other = if first { clipboard.pos2 } else { clipboard.pos1 };
        if other == Some(here) {
            return Err(Fail::key("commands.admin.blueprint.set-different-pos", &[]));
        }
        *(if first { &mut clipboard.pos1 } else { &mut clipboard.pos2 }) = Some(here);
        clipboard.origin = None;
        self.clipboards.lock().unwrap().insert(call.user.id(), clipboard);
        let key = if first { "commands.admin.blueprint.set-pos1" } else { "commands.admin.blueprint.set-pos2" };
        self.tell(call.user, key, &[("vector", &xyz(here))]);
        Ok(())
    }

    /// `origin`: the copy is measured from the block the admin is looking at, and a paste
    /// puts that block where the admin stands then.
    fn blueprint_origin<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let clipboard = self.clipboard(&call.user.id());
        if clipboard.pos1.is_none() || clipboard.pos2.is_none() {
            return Err(Fail::key("commands.admin.blueprint.need-pos1-pos2", &[]));
        }
        let Some(seen) = call.user.looked_at_block(ORIGIN_REACH) else {
            return Err(Fail::key("commands.admin.blueprint.look-at-a-block", &[]));
        };
        self.change_clipboard(&call.user.id(), |clipboard| clipboard.origin = Some(seen));
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    /// `copy [air] [biome] [nowater]`: reads the box into the clipboard, a part each tick.
    fn blueprint_copy<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if call.args.len() > 2 {
            return Err(Fail::Usage);
        }
        let player = call.user.id();
        let clipboard = self.clipboard(&player);
        if clipboard.copying {
            return Err(Fail::key("commands.admin.blueprint.mid-copy", &[]));
        }
        let (Some(pos1), Some(pos2)) = (clipboard.pos1, clipboard.pos2) else {
            return Err(Fail::key("commands.admin.blueprint.need-pos1-pos2", &[]));
        };
        let world = call.platform.world(&clipboard.world).ok_or_else(|| Fail::key("general.errors.wrong-world", &[]))?;
        let said = |word: &str| call.args.iter().any(|arg| arg.eq_ignore_ascii_case(word));
        let (min, max) = (
            BlockPos::new(pos1.x.min(pos2.x), pos1.y.min(pos2.y), pos1.z.min(pos2.z)),
            BlockPos::new(pos1.x.max(pos2.x), pos1.y.max(pos2.y), pos1.z.max(pos2.z)),
        );
        let job = CopyJob {
            origin: clipboard.origin.unwrap_or_else(|| block_of(call.user.position())),
            player: player.clone(),
            world: clipboard.world.clone(),
            min,
            max,
            air: said("air"),
            no_water: said("nowater"),
            done: 0,
            count: 0,
            percent: 0,
            waited: 0,
            mobs: HashMap::new(),
            blueprint: Blueprint::default(),
        };
        let origin = job.origin;
        self.change_clipboard(&player, |clipboard| (clipboard.copying, clipboard.blueprint, clipboard.origin) = (true, None, Some(origin)));
        self.tell(call.user, "commands.admin.blueprint.copying", &[]);
        let (min, max) = job.chunks();
        world.request_chunks(min, max);
        self.copy_later(call.platform, job);
        Ok(())
    }

    fn copy_later<P: Platform>(self: &Arc<Self>, platform: &P, job: CopyJob) {
        let this = self.clone();
        platform.run_later(1, Box::new(move |platform: P| Box::pin(async move { this.copy_some(platform, job).await })));
    }

    /// Reads the next part of a copy and, when it is the last, fills the clipboard.
    async fn copy_some<P: Platform>(self: &Arc<Self>, platform: P, mut job: CopyJob) {
        let (chunk_min, chunk_max) = job.chunks();
        let world = platform.world(&job.world);
        let id = job.player.clone();
        let player = platform.player(&id);
        let stop = |error: Option<&str>| {
            if let Some(world) = &world {
                world.release_chunks(chunk_min, chunk_max);
            }
            self.change_clipboard(&id, |clipboard| clipboard.copying = false);
            if let (Some(player), Some(error)) = (&player, error) {
                self.tell(player, "bentobox-rs.errors.general", &[("error", error)]);
            }
        };
        let (Some(world), Some(player)) = (&world, &player) else {
            // The admin left, and their clipboard with them.
            stop(None);
            self.clipboards.lock().unwrap().remove(&id);
            return;
        };
        if !world.chunks_loaded(chunk_min, chunk_max) {
            job.waited += 1;
            if job.waited > MAX_CHUNK_WAIT_TICKS {
                return stop(Some("the chunks to copy did not load"));
            }
            return self.copy_later(&platform, job);
        }
        if job.done == 0 {
            let (min, max) = (job.min, job.max);
            let found = world.mobs_in([min.x, min.y, min.z].map(f64::from), [max.x + 1, max.y + 1, max.z + 1].map(f64::from));
            for mob in found {
                job.mobs.entry(block_of(mob.at)).or_default().push(BlueprintEntity::of(&mob));
            }
        }
        let total = job.total();
        let until = (job.done + COPY_BLOCKS_PER_TICK).min(total);
        while job.done < until {
            let pos = job.place(job.done);
            job.done += 1;
            if Self::copy_block(world, &mut job, pos).await {
                job.count += 1;
            }
        }
        let percent = job.done * 100 / total.max(1);
        if percent > job.percent {
            job.percent = percent;
            player.send_action_bar(&self.tr(&player.locale(), "commands.admin.blueprint.copied-percent", &[("number", &percent.to_string())]));
        }
        if job.done < total {
            return self.copy_later(&platform, job);
        }
        stop(None);
        let [x_size, y_size, z_size] = job.sides().map(|side| side as i32);
        let blueprint = Blueprint { x_size, y_size, z_size, ..job.blueprint };
        self.change_clipboard(&id, |clipboard| clipboard.blueprint = Some(Arc::new(blueprint)));
        self.tell(player, "general.success", &[]);
        self.tell(player, "commands.admin.blueprint.copied-blocks", &[("number", &job.count.to_string())]);
    }

    /// Copies what is at one place. Returns false if there was nothing there to copy.
    async fn copy_block<W: WorldAccess>(world: &W, job: &mut CopyJob, pos: BlockPos) -> bool {
        let name = BlockSpec::parse(&world.get_block(pos)).name;
        let is_air = matches!(name.as_str(), AIR | "minecraft:cave_air" | "minecraft:void_air");
        let left_out = (is_air && !job.air) || (name == "minecraft:water" && job.no_water);
        let mobs = job.mobs.remove(&pos);
        if left_out && mobs.is_none() {
            return false;
        }
        let at = [pos.x - job.origin.x, pos.y - job.origin.y, pos.z - job.origin.z].map(f64::from);
        if let Some(mobs) = mobs {
            job.blueprint.entities.push((at, mobs));
        }
        if left_out {
            return true;
        }
        let data = BlockSpec { properties: world.block_properties(pos), name, nbt: None };
        let contents = if is_air { Default::default() } else { world.block_contents(pos).await };
        let block = BlueprintBlock::of(data.id(), &contents);
        if hangs_on_others(&data.name) {
            job.blueprint.blocks.push((at, BlueprintBlock::plain(AIR)));
            job.blueprint.attached.push((at, block));
            return true;
        }
        // The highest bedrock is the one that goes at an island's centre.
        if data.name == "minecraft:bedrock" && job.blueprint.bedrock.is_none_or(|bedrock| at[1] > bedrock[1]) {
            job.blueprint.bedrock = Some(at);
        }
        job.blueprint.blocks.push((at, block));
        true
    }

    /// `paste`: builds the clipboard where the admin stands, as it was copied.
    fn blueprint_paste<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let player = call.user.id();
        let clipboard = self.clipboard(&player);
        let Some(blueprint) = clipboard.blueprint.filter(|_| !clipboard.copying) else {
            return Err(Fail::key("commands.admin.blueprint.copy-first", &[]));
        };
        let (origin, world_name) = (block_of(call.user.position()), call.user.world());
        let world = call.platform.world(&world_name).ok_or_else(|| Fail::key("general.errors.wrong-world", &[]))?;
        let (min, max) = blueprint.chunks_from(origin);
        world.request_chunks(min, max);
        self.tell(call.user, "commands.admin.blueprint.paste.pasting", &[]);
        self.paste_later(call.platform, (player, world_name, origin, blueprint), 0);
        Ok(())
    }

    fn paste_later<P: Platform>(self: &Arc<Self>, platform: &P, paste: (PlayerId, String, BlockPos, Arc<Blueprint>), waited: u32) {
        let this = self.clone();
        platform.run_later(1, Box::new(move |platform: P| Box::pin(async move { this.paste_clipboard(platform, paste, waited).await })));
    }

    async fn paste_clipboard<P: Platform>(self: &Arc<Self>, platform: P, paste: (PlayerId, String, BlockPos, Arc<Blueprint>), waited: u32) {
        let (id, world_name, origin, blueprint) = &paste;
        let Some(world) = platform.world(world_name) else { return };
        let (min, max) = blueprint.chunks_from(*origin);
        let player = platform.player(id);
        if !world.chunks_loaded(min, max) {
            if waited < MAX_CHUNK_WAIT_TICKS {
                return self.paste_later(&platform, paste, waited + 1);
            }
            world.release_chunks(min, max);
            if let Some(player) = &player {
                self.tell(player, "bentobox-rs.errors.general", &[("error", "the chunks to paste in did not load")]);
            }
            return;
        }
        let pasted = blueprint.paste_as_copied(&world, *origin).await;
        world.release_chunks(min, max);
        for problem in &pasted.problems {
            platform.log(true, &format!("{}: blueprint {}: {problem}", self.game_mode.name(), blueprint.name));
        }
        // As in Java, the corners now mark what was pasted, ready to be copied again.
        if let Some((low, high)) = blueprint.bounds() {
            let corner = |at: [i32; 3]| Some(BlockPos::new(origin.x + at[0], origin.y + at[1], origin.z + at[2]));
            self.change_clipboard(id, |clipboard| {
                (clipboard.pos1, clipboard.pos2, clipboard.origin) = (corner(low), corner(high), None);
                clipboard.world = world_name.clone();
            });
        }
        if let Some(player) = &player {
            self.tell(player, "general.success", &[]);
        }
    }

    /// `save <name>`: writes the clipboard to the blueprints folder.
    fn blueprint_save<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [display_name] = call.args else { return Err(Fail::Usage) };
        let player = call.user.id();
        let clipboard = self.clipboard(&player);
        let Some(blueprint) = clipboard.blueprint.filter(|_| !clipboard.copying) else {
            return Err(Fail::key("commands.admin.blueprint.copy-first", &[]));
        };
        if blueprint.bedrock.is_none() {
            return Err(Fail::key("commands.admin.blueprint.bedrock-required", &[]));
        }
        let name = sanitize(display_name);
        if self.blueprint_exists(&name) {
            self.ask_confirmation(&call, Some("commands.admin.blueprint.file-exists"))?;
        }
        let blueprint = Blueprint { name, display_name: Some(display_name.to_string()), ..(*blueprint).clone() };
        self.write_blueprint_file(&blueprint).map_err(|error| Fail::key("commands.admin.blueprint.could-not-save", &[("message", &error)]))?;
        self.change_clipboard(&player, |clipboard| clipboard.blueprint = Some(Arc::new(blueprint)));
        self.reload_blueprints(call.platform);
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    /// `load <name>`: reads a blueprint from the folder into a fresh clipboard.
    fn blueprint_load<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let name = sanitize(name);
        let mut blueprint = self.read_blueprint_file(&name).map_err(|error| {
            call.platform.log(true, &format!("{}: could not load blueprint {name}: {error}", self.game_mode.name()));
            Fail::key("commands.admin.blueprint.could-not-load", &[])
        })?;
        if blueprint.bedrock.is_none() {
            // As in Java: a blueprint has to have a block for the island's centre.
            let middle = [blueprint.x_size / 2, blueprint.y_size / 2, blueprint.z_size / 2].map(f64::from);
            blueprint.bedrock = Some(middle);
            blueprint.blocks.retain(|(at, _)| *at != middle);
            blueprint.blocks.push((middle, BlueprintBlock::plain("minecraft:bedrock")));
            let warning =
                format!("{}: blueprint {name} had no bedrock block in it so one was added in the center. You should check it.", self.game_mode.name());
            call.platform.log(true, &warning);
        }
        self.clipboards.lock().unwrap().insert(call.user.id(), Clipboard { blueprint: Some(Arc::new(blueprint)), ..Default::default() });
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    /// `list`: the blueprints in the folder.
    fn blueprint_list<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let names = self.blueprint_files();
        if names.is_empty() {
            return Err(Fail::key("commands.admin.blueprint.list.no-blueprints", &[]));
        }
        self.tell(call.user, "commands.admin.blueprint.list.available-blueprints", &[]);
        names.iter().for_each(|name| call.user.send_message(name));
        Ok(())
    }

    /// `delete <name>`: removes a blueprint's file, once the command is repeated.
    fn blueprint_delete<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let name = sanitize(name);
        if !self.blueprint_exists(&name) {
            return Err(Fail::key("commands.admin.blueprint.delete.no-blueprint", &[("name", &name)]));
        }
        self.ask_confirmation(&call, Some("commands.admin.blueprint.delete.confirmation"))?;
        for path in self.blueprint_paths(&name).iter().filter(|path| path.is_file()) {
            std::fs::remove_file(path).map_err(|error| Fail::Message(format!("Could not delete Blueprint {error}")))?;
        }
        self.reload_blueprints(call.platform);
        self.tell(call.user, "commands.admin.blueprint.delete.success", &[("name", &name)]);
        Ok(())
    }

    /// `rename <name> <new name>`: saves a blueprint under a new name and removes the old
    /// file. As in Java, bundles that name the blueprint are not changed.
    fn blueprint_rename<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [from, display_name] = call.args else { return Err(Fail::Usage) };
        let (from, to) = (sanitize(from), sanitize(display_name));
        if from == to {
            return Err(Fail::key("commands.admin.blueprint.rename.pick-different-name", &[]));
        }
        if !self.blueprint_exists(&from) {
            return Err(Fail::key("commands.admin.blueprint.no-such-file", &[]));
        }
        self.ask_confirmation(&call, self.blueprint_exists(&to).then_some("commands.admin.blueprint.file-exists"))?;
        let blueprint = self.read_blueprint_file(&from).map_err(|error| {
            call.platform.log(true, &format!("{}: could not load blueprint {from}: {error}", self.game_mode.name()));
            Fail::key("commands.admin.blueprint.could-not-load", &[])
        })?;
        let blueprint = Blueprint { name: to.clone(), display_name: Some(display_name.to_string()), ..blueprint };
        self.write_blueprint_file(&blueprint).map_err(|error| Fail::key("commands.admin.blueprint.could-not-save", &[("message", &error)]))?;
        for path in self.blueprint_paths(&from).iter().chain(&self.blueprint_paths(&to)[1..]).filter(|path| path.is_file()) {
            // What is left behind is only an old copy.
            let _ = std::fs::remove_file(path);
        }
        self.reload_blueprints(call.platform);
        self.tell(call.user, "commands.admin.blueprint.rename.success", &[("old", &from), ("name", &to), ("display", display_name)]);
        Ok(())
    }
}
