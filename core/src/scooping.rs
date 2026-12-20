//! Obsidian scooping: a player who turned their lava into obsidian gets it back by
//! clicking the obsidian with an empty bucket. Java BentoBox's `ObsidianScoopingListener`.

use crate::flags::Flag;
use crate::gamemode::{ChestItem, GameMode};
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::types::BlockPos;
use crate::{BentoBox, RanksManager};

const OBSIDIAN: &str = "minecraft:obsidian";
const BUCKET: &str = "minecraft:bucket";
const LAVA_BUCKET: &str = "minecraft:lava_bucket";
const COOLDOWN: &str = "obsidian-scooping";
const TOLD: &str = "obsidian-scooping-told";

impl<G: GameMode> BentoBox<G> {
    /// Says why not, once: one click reaches the server more than once, and a held
    /// button many times.
    fn refuse_scoop<U: PlayerHandle>(&self, player: &U, now: u64, key: &str, vars: &[(&str, &str)]) {
        let id = player.id().to_string();
        if self.cooldown_left(now, TOLD, &id, None).is_none() {
            self.set_cooldown(now, TOLD, &id, None, 2);
            self.tell(player, key, vars);
        }
    }

    /// Called when a player right-clicks the block at `pos` with their main hand;
    /// `beside` is the block on the side that was clicked. Turns a lone obsidian block
    /// back into a bucket of lava for a survival player on their own island who clicked
    /// with an empty bucket. Returns true if it did, and the click must then do no more.
    pub async fn scoop_obsidian<P: Platform, U: PlayerHandle>(&self, platform: &P, player: &U, pos: BlockPos, beside: BlockPos) -> bool {
        let settings = self.game_mode.settings();
        let world_name = player.world();
        if !settings.has_world(&world_name) || !self.world_flag(Flag::ObsidianScooping) || player.game_mode() != "SURVIVAL" {
            return false;
        }
        let Some(world) = platform.world(&world_name) else { return false };
        let name = |pos: BlockPos| crate::BlockSpec::parse(&world.get_block(pos)).name;
        if name(pos) != OBSIDIAN || name(beside) == "minecraft:water" || player.held_item().await.as_deref() != Some(BUCKET) {
            return false;
        }
        // Only on an island the player belongs to.
        let id = player.id();
        if !self.island_at(&world_name, pos).is_some_and(|island| island.rank_of(&id) >= RanksManager::MEMBER_RANK) {
            return false;
        }
        // The wait stops lava being made from nothing over and over. Operators and those
        // with `mod.bypasscooldowns` do not wait.
        let now = platform.now_ms();
        if !self.skips_cooldowns(player).await && self.cooldown_left(now, COOLDOWN, &id.to_string(), None).is_some() {
            self.refuse_scoop(player, now, "protection.flags.OBSIDIAN_SCOOPING.cooldown", &[]);
            return false;
        }
        // A block of a portal, or of anything built, is not a mistake to undo.
        let radius = settings.obsidian_scooping_radius.clamp(0, 15);
        let around = (-radius..=radius).flat_map(|x| (-radius..=radius).flat_map(move |y| (-radius..=radius).map(move |z| (x, y, z))));
        if around.filter(|offset| *offset != (0, 0, 0)).any(|(x, y, z)| name(BlockPos::new(pos.x + x, pos.y + y, pos.z + z)) == OBSIDIAN) {
            self.refuse_scoop(player, now, "protection.flags.OBSIDIAN_SCOOPING.obsidian-nearby", &[("radius", &radius.to_string())]);
            return false;
        }
        // A single bucket fills in the hand. One of a stack is taken, and the full
        // bucket goes wherever there is room.
        if !player.swap_held_item(BUCKET, LAVA_BUCKET).await {
            if player.take_item(&crate::items::ItemMatch::any(BUCKET), 1).await == 0 {
                return false;
            }
            player.give_item(&ChestItem { item: LAVA_BUCKET.into(), count: 1, ..ChestItem::default() }).await;
        }
        self.set_cooldown(now, COOLDOWN, &id.to_string(), None, settings.obsidian_scooping_cooldown.max(1) * 60);
        let _ = world.set_block(pos, "minecraft:air").await;
        self.tell(player, "protection.flags.OBSIDIAN_SCOOPING.scooping", &[]);
        world.play_sound(player.position(), "minecraft:item.bucket.fill_lava", 1.0, 1.0);
        true
    }
}
