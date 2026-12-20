//! A scripted player: joins the server and says what it saw.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use azalea::protocol::account::Account;
use azalea::container::handle::ContainerHandleRef;
use azalea::core::direction::Direction;
use azalea::entity::EntityKindComponent;
use azalea::entity::metadata::{AbstractAgeableBaby, CustomName as EntityName};
use azalea::interact::BlockStatePredictionHandler;
use azalea::protocol::common::optional_nbt_tag::OptionalNbtTag;
use azalea::protocol::common::sign_text_slot::SignTextSlot;
use azalea::protocol::packets::game::s_interact::InteractionHand;
use azalea::protocol::packets::game::s_player_action::Action;
use azalea::protocol::packets::game::s_use_item_on::BlockHit;
use azalea::protocol::packets::game::{ClientboundGamePacket, ServerboundCustomClickAction, ServerboundPlayerAction, ServerboundSignUpdate, ServerboundUseItemOn};
use azalea::protocol::simdnbt::owned::{Nbt, NbtCompound};
use azalea::registry::data::Dialog;
use azalea::registry::Holder;
use azalea::registry::item::ItemComponentsExt;
use azalea::registry::item::components::{CustomName, Enchantments, Lore};
use azalea::{BlockPos, Client, Event, Vec3};

/// How long a bot waits for something before the scenario fails.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Seen {
    chat: Vec<String>,
    action_bar: Vec<String>,
    /// The button ids of each dialog shown, oldest first.
    dialogs: Vec<Vec<String>>,
    spawned: bool,
    deaths: u32,
    /// Where the server last opened a sign editor for the bot.
    sign_editor: Option<BlockPos>,
    /// The data of the block entities the server has sent, such as a sign's text, as text.
    block_entities: HashMap<BlockPos, String>,
    /// What the server has said of each entity, by the entity's number: each field of
    /// its data by the field's index, as text.
    entity_data: HashMap<i32, HashMap<u8, String>>,
}

pub struct Bot {
    pub name: String,
    pub client: Client,
    seen: Arc<Mutex<Seen>>,
}

/// An item in a panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub slot: u16,
    pub kind: String,
    pub name: String,
    pub lore: Vec<String>,
    /// The name and description with their colours, to tell a change of colour by.
    pub styled: String,
}

/// A mob or other entity the bot can see.
#[derive(Clone, Debug)]
pub struct Mob {
    pub position: Vec3,
    /// True for a mob that is still growing.
    pub baby: bool,
    /// Its custom name, or nothing.
    pub name: String,
    /// The fields of its data the server has sent, by index, as text. A sheep's field 18
    /// is `Byte(n)`: its colour is `n & 15` (white 0, orange 1, ... red 14, black 15).
    pub data: HashMap<u8, String>,
}

/// The panel a bot has open.
pub struct Panel {
    handle: ContainerHandleRef,
    pub title: String,
    pub items: Vec<Item>,
}

/// The ids of a dialog's buttons in the order a player sees them: yes then no, or the
/// list of choices.
fn dialog_buttons(dialog: &Holder<Dialog, Nbt>) -> Vec<String> {
    let Holder::Direct(Nbt::Some(dialog)) = dialog else { return Vec::new() };
    let id = |button: &NbtCompound| button.compound("action").and_then(|action| action.string("id")).map(|id| id.to_str().into_owned());
    let mut ids = Vec::new();
    for key in ["yes", "no"] {
        ids.extend(dialog.compound(key).and_then(id));
    }
    if let Some(actions) = dialog.list("actions").and_then(|list| list.compounds()) {
        ids.extend(actions.iter().filter_map(id));
    }
    ids
}

fn pause(ms: u64) -> tokio::time::Sleep {
    tokio::time::sleep(Duration::from_millis(ms))
}

/// Types a command into the server's console.
pub fn console(command: &str) {
    println!("  [console] {command}");
    let path = std::env::var("BOT_CONSOLE").expect("BOT_CONSOLE is not set: use run.sh");
    let mut pipe = std::fs::OpenOptions::new().write(true).open(path).expect("the server's console");
    writeln!(pipe, "{command}").expect("write to the console");
}

impl Bot {
    /// Joins the server and waits until the bot is in the world.
    pub async fn join(name: &str) -> Bot {
        let server = std::env::var("BOT_SERVER").unwrap_or_else(|_| "127.0.0.1:25590".into());
        let (client, mut events) = Client::join(Account::offline(name), server.as_str()).await.expect("the server's address");
        // A bot that has left stays away.
        client.ecs.write().remove_resource::<azalea::auto_reconnect::AutoReconnectDelay>();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (theirs, who) = (seen.clone(), name.to_string());
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                let mut seen = theirs.lock().unwrap();
                match event {
                    Event::Spawn => seen.spawned = true,
                    Event::Chat(message) => {
                        let text = message.message().to_string();
                        println!("  [{who}] sees: {text}");
                        seen.chat.push(text);
                    }
                    Event::Packet(packet) => match packet.as_ref() {
                        ClientboundGamePacket::ShowDialog(dialog) => {
                            let ids = dialog_buttons(&dialog.dialog);
                            println!("  [{who}] sees a dialog with {} buttons", ids.len());
                            seen.dialogs.push(ids);
                        }
                        ClientboundGamePacket::SetActionBarText(bar) => {
                            let text = bar.text.to_string();
                            if !text.is_empty() && seen.action_bar.last() != Some(&text) {
                                println!("  [{who}] action bar: {text}");
                                seen.action_bar.push(text);
                            }
                        }
                        ClientboundGamePacket::OpenSignEditor(editor) => {
                            println!("  [{who}] sees a sign editor at {:?}", editor.pos);
                            seen.sign_editor = Some(editor.pos);
                        }
                        ClientboundGamePacket::SetEntityData(data) => {
                            let fields = seen.entity_data.entry(data.id.0).or_default();
                            for item in data.packed_items.iter() {
                                fields.insert(item.index, format!("{:?}", item.value));
                            }
                        }
                        ClientboundGamePacket::BlockEntityData(data) => {
                            seen.block_entities.insert(data.pos, format!("{:?}", data.tag));
                        }
                        ClientboundGamePacket::LevelChunkWithLight(chunk) => {
                            for entity in &chunk.chunk_data.block_entities {
                                let (x, z) = (i32::from(entity.packed_xz >> 4), i32::from(entity.packed_xz & 15));
                                let pos = BlockPos::new(chunk.x * 16 + x, i32::from(entity.y as i16), chunk.z * 16 + z);
                                seen.block_entities.insert(pos, format!("{:?}", entity.tag));
                            }
                        }
                        _ => {}
                    },
                    Event::Disconnect(reason) => println!("  [{who}] disconnected: {}", reason.map(|r| r.to_string()).unwrap_or_default()),
                    Event::Death(_) => {
                        println!("  [{who}] died");
                        seen.deaths += 1;
                    }
                    _ => {}
                }
            }
        });
        let bot = Bot { name: name.into(), client, seen };
        bot.wait("to be in the world", |seen| seen.spawned.then_some(())).await;
        pause(1500).await;
        bot
    }

    pub fn leave(&self) {
        self.client.disconnect();
    }

    async fn wait<T>(&self, what: &str, check: impl Fn(&mut Seen) -> Option<T>) -> T {
        let until = tokio::time::Instant::now() + PATIENCE;
        loop {
            if let Some(found) = check(&mut self.seen.lock().unwrap()) {
                return found;
            }
            assert!(tokio::time::Instant::now() < until, "{} waited for {what}", self.name);
            pause(50).await;
        }
    }

    /// Runs a command, given without its slash.
    pub fn command(&self, command: &str) {
        println!("  [{}] /{command}", self.name);
        self.client.write_command_packet(command);
    }

    /// Says something in chat.
    pub fn say(&self, message: &str) {
        println!("  [{}] says: {message}", self.name);
        self.client.write_chat_packet(message);
    }

    /// Waits for a chat line containing this, and forgets it and everything before it.
    pub async fn expect_chat(&self, part: &str) -> String {
        self.wait(&format!("chat containing {part:?}"), |seen| {
            let at = seen.chat.iter().position(|line| line.contains(part))?;
            seen.chat.drain(..=at).last()
        })
        .await
    }

    /// Runs a command and waits for chat containing this.
    pub async fn command_says(&self, command: &str, part: &str) -> String {
        self.forget();
        self.command(command);
        self.expect_chat(part).await
    }

    /// Waits for the action bar to show text containing this.
    pub async fn expect_action_bar(&self, part: &str) -> String {
        self.wait(&format!("an action bar containing {part:?}"), |seen| {
            let at = seen.action_bar.iter().position(|line| line.contains(part))?;
            seen.action_bar.drain(..=at).last()
        })
        .await
    }

    /// True if chat containing this has been seen and not forgotten.
    pub fn heard(&self, part: &str) -> bool {
        self.seen.lock().unwrap().chat.iter().any(|line| line.contains(part))
    }

    /// Forgets the chat, action bars and dialogs seen so far.
    pub fn forget(&self) {
        let mut seen = self.seen.lock().unwrap();
        seen.chat.clear();
        seen.action_bar.clear();
        seen.dialogs.clear();
    }

    /// The bot's health points: 20 when unhurt.
    pub fn health(&self) -> f32 {
        self.client.health().expect("the bot's health")
    }

    pub fn deaths(&self) -> u32 {
        self.seen.lock().unwrap().deaths
    }

    /// Waits for a dialog and returns its buttons' ids, in the order shown.
    pub async fn dialog(&self) -> Vec<String> {
        self.wait("a dialog", |seen| (!seen.dialogs.is_empty()).then(|| seen.dialogs.remove(0))).await
    }

    /// Clicks a dialog button.
    pub fn click_dialog(&self, id: &str) {
        println!("  [{}] clicks dialog button {id}", self.name);
        self.client.write_packet(ServerboundCustomClickAction { id: id.into(), payload: OptionalNbtTag(None) });
    }

    /// Waits for a dialog and clicks its button with this number, from 0.
    pub async fn answer_dialog(&self, button: usize) {
        let buttons = self.dialog().await;
        let id = buttons.get(button).unwrap_or_else(|| panic!("the dialog has {} buttons, not {}", buttons.len(), button + 1));
        self.click_dialog(id);
    }

    /// Waits for a panel whose title contains this.
    pub async fn panel(&self, title: &str) -> Panel {
        let until = tokio::time::Instant::now() + PATIENCE;
        loop {
            if let Some(panel) = self.open_panel()
                && panel.title.contains(title)
                && !panel.items.is_empty()
            {
                println!("  [{}] sees panel {:?} with {} items", self.name, panel.title, panel.items.len());
                return panel;
            }
            assert!(tokio::time::Instant::now() < until, "{} waited for a panel called {title:?}", self.name);
            pause(100).await;
        }
    }

    fn open_panel(&self) -> Option<Panel> {
        let handle = self.client.get_container().ok()?;
        if handle.id() == 0 {
            return None;
        }
        let title = handle.title().ok()??.to_string();
        let mut items = Vec::new();
        for slot in handle.contents().ok()?.iter() {
            let Ok(stack) = slot.item() else { continue };
            let Some(data) = stack.as_present() else { continue };
            items.push(Item {
                slot: slot.index(),
                kind: format!("{:?}", data.kind),
                name: data.get_component::<CustomName>().map(|name| name.name.to_string()).unwrap_or_default(),
                lore: data.get_component::<Lore>().map(|lore| lore.lines.iter().map(ToString::to_string).collect()).unwrap_or_default(),
                styled: format!("{:?} {:?}", data.get_component::<CustomName>(), data.get_component::<Lore>()),
            });
        }
        Some(Panel { handle, title, items })
    }

    pub fn position(&self) -> Vec3 {
        self.client.position().expect("the bot's position")
    }

    /// The block the bot stands on.
    pub fn block_below(&self) -> BlockPos {
        let at = self.position();
        BlockPos::new(at.x.floor() as i32, (at.y - 0.5).floor() as i32, at.z.floor() as i32)
    }

    /// What kind of block is there, such as `GrassBlock`.
    pub fn block_at(&self, pos: BlockPos) -> String {
        let state = self.client.world().expect("the world").read().get_block_state(pos);
        state.map(|state| format!("{:?}", azalea::registry::builtin::BlockKind::from(state))).unwrap_or_default()
    }

    /// Mines a block, as a player would by holding the button down.
    pub async fn mine(&self, pos: BlockPos) {
        println!("  [{}] mines {pos:?}", self.name);
        self.client.look_at(pos.center());
        tokio::time::timeout(Duration::from_secs(20), self.client.mine(pos)).await.unwrap_or_else(|_| panic!("{} could not mine {pos:?}", self.name));
        // `mine` can be back before the bot has begun, so wait until it is really done.
        pause(300).await;
        let mut late = 0;
        while self.client.is_mining() {
            assert!(late < 200, "{} is still mining {pos:?}", self.name);
            late += 1;
            pause(100).await;
        }
        if late > 0 {
            println!("  [{}] was still mining for {late} tenths of a second", self.name);
        }
        pause(500).await;
    }

    /// Puts items in the bot's inventory, as the console's `give` does. Into an empty
    /// inventory they land in the hand.
    pub async fn give(&self, item: &str, count: u32) {
        console(&format!("give {} {item} {count}", self.name));
        pause(1000).await;
    }

    /// How many of an item, such as `Apple`, the bot carries. Close any panel first: an
    /// open panel's items are counted too.
    pub fn count_of(&self, kind: &str) -> i32 {
        let menu = self.client.menu().expect("the bot's inventory");
        menu.slots().iter().filter(|stack| format!("{:?}", stack.kind()) == kind).map(|stack| stack.count()).sum()
    }

    /// The kind of item in the bot's hand, such as `Apple`; `Air` for an empty hand.
    pub fn held(&self) -> String {
        let menu = self.client.menu().expect("the bot's inventory");
        let slot = 36 + usize::from(self.client.selected_hotbar_slot().unwrap_or(0));
        menu.slots().get(slot).map_or_else(|| "Air".into(), |stack| format!("{:?}", stack.kind()))
    }

    /// Holds what is in this slot of the hotbar, from 0.
    pub async fn hold(&self, slot: u8) {
        self.client.set_selected_hotbar_slot(slot);
        pause(300).await;
    }

    /// Uses what the bot holds on a face of a block, as a right click does: with a block
    /// in the hand, that places it against the face.
    pub async fn place_against(&self, against: BlockPos, face: Direction) {
        println!("  [{}] right-clicks the {face:?} face of {against:?}", self.name);
        let normal = face.normal();
        let centre = against.center();
        let location = Vec3::new(centre.x + f64::from(normal.x) * 0.5, centre.y + f64::from(normal.y) * 0.5, centre.z + f64::from(normal.z) * 0.5);
        self.client.look_at(location);
        pause(200).await;
        let seq = self.client.ecs.write().get_mut::<BlockStatePredictionHandler>(self.client.entity).expect("the bot's block predictions").start_predicting();
        let block_hit = BlockHit { block_pos: against, direction: face, location, inside: false, world_border: false };
        self.client.write_packet(ServerboundUseItemOn { hand: InteractionHand::MainHand, block_hit, seq });
        pause(500).await;
    }

    /// Uses what the bot holds on what it looks at, as a bucket on water.
    pub async fn use_on_fluid(&self, pos: BlockPos) {
        println!("  [{}] uses a {} on {pos:?}", self.name, self.held());
        self.client.look_at(pos.center());
        pause(300).await;
        self.client.start_use_item();
        pause(1000).await;
    }

    /// Draws the bow the bot holds and lets an arrow go at a point.
    pub async fn shoot_at(&self, point: Vec3) {
        println!("  [{}] shoots a {} at {point:?}", self.name, self.held());
        self.client.look_at(point);
        pause(300).await;
        self.client.start_use_item();
        pause(1500).await;
        self.client.write_packet(ServerboundPlayerAction { action: Action::ReleaseUseItem, pos: BlockPos::new(0, 0, 0), direction: Direction::Down, seq: 0 });
        pause(1500).await;
    }

    /// Places the sign the bot holds on top of a block and writes its front. The sign
    /// stands on `on` and faces the bot. Returns where the sign is.
    pub async fn place_sign(&self, on: BlockPos, lines: [&str; 4]) -> BlockPos {
        self.write_sign(on, Direction::Up, lines).await
    }

    /// Writes the front of a sign that is already there, as a right click on it lets a
    /// player do.
    pub async fn edit_sign(&self, sign: BlockPos, lines: [&str; 4]) {
        let edited = self.write_sign(sign, Direction::West, lines).await;
        assert_eq!(edited, sign, "the editor is for the sign clicked");
    }

    /// Right-clicks a block and fills in the sign editor that opens.
    async fn write_sign(&self, click: BlockPos, face: Direction, lines: [&str; 4]) -> BlockPos {
        self.seen.lock().unwrap().sign_editor = None;
        self.place_against(click, face).await;
        let pos = self.wait("a sign editor", |seen| seen.sign_editor.take()).await;
        println!("  [{}] writes {lines:?} on the sign at {pos:?}", self.name);
        self.client.write_packet(ServerboundSignUpdate { pos, lines: lines.map(str::to_string), slot: SignTextSlot::Front });
        pause(1000).await;
        pos
    }

    /// What the server has said of the block entity there, such as the text and colours
    /// of a sign, in NBT's debug form. Empty if it has said nothing.
    pub fn block_entity(&self, pos: BlockPos) -> String {
        self.seen.lock().unwrap().block_entities.get(&pos).cloned().unwrap_or_default()
    }

    /// Which way the bot looks: yaw from 0 to 360 (0 is south, 90 west), and pitch
    /// (positive is down).
    pub fn facing(&self) -> (f32, f32) {
        let direction = self.client.direction().expect("the bot's direction");
        (direction.y_rot().rem_euclid(360.0), direction.x_rot())
    }

    /// Hits the nearest entity of this kind, such as `Cow`. Panics if none is in sight.
    pub fn attack_nearest(&self, kind: &str) {
        let found = self.client.nearest_entity_by::<&EntityKindComponent, ()>(|found: &EntityKindComponent| format!("{:?}", found.0) == kind);
        let entity = found.expect("the bot's world").unwrap_or_else(|| panic!("{} sees no {kind}", self.name));
        println!("  [{}] hits a {kind}", self.name);
        let _ = entity.look_at();
        entity.attack();
    }

    /// The lines of the server's log.
    pub fn server_log() -> String {
        let path = std::env::var("BOT_LOG").expect("BOT_LOG is not set: use run.sh");
        String::from_utf8_lossy(&std::fs::read(path).expect("the server's log")).into_owned()
    }

    /// Mines a block until it is gone, for blocks that do not come back.
    pub async fn break_block(&self, pos: BlockPos) {
        for attempt in 1..=3 {
            self.mine(pos).await;
            for _ in 0..20 {
                if self.block_at(pos) == "Air" {
                    println!("  [{}] broke {pos:?} at attempt {attempt}", self.name);
                    return;
                }
                pause(100).await;
            }
        }
        panic!("{} could not break the {} at {pos:?}", self.name, self.block_at(pos));
    }

    /// Turns the bot's head to look at a point.
    pub async fn look_at(&self, point: Vec3) {
        self.client.look_at(point);
        pause(500).await;
    }

    /// Walks straight towards a block for a time.
    pub async fn walk_to(&self, pos: BlockPos, ms: u64) {
        self.look_at(Vec3::new(f64::from(pos.x) + 0.5, f64::from(pos.y) + 1.6, f64::from(pos.z) + 0.5)).await;
        self.client.walk(azalea::WalkDirection::Forward);
        pause(ms).await;
        self.client.walk(azalea::WalkDirection::None);
        pause(300).await;
    }

    /// Opens the container block there, as a right click does, and says what is in it.
    pub async fn container_at(&self, pos: BlockPos) -> Vec<Item> {
        // More than one try: a busy server can be slow to open it, or close it again
        // before it has been read.
        for attempt in 1..=6 {
            // The library takes any news of an inventory for the container having opened, so
            // what it returns can be the one before. What counts is which is open in the end.
            let opening = self.client.open_container_at(pos).await;
            pause(400 * attempt).await;
            let handle = self.client.get_container().expect("the bot's inventory");
            let slots = match handle.contents() {
                Ok(slots) if handle.id() != 0 => slots,
                _ => {
                    println!("  [{}] attempt {attempt}: the container at {pos:?} is not open", self.name);
                    drop(opening);
                    handle.send_close();
                    pause(700).await;
                    continue;
                }
            };
            let mut items = Vec::new();
            for slot in slots.iter() {
                let Ok(stack) = slot.item() else { continue };
                let Some(data) = stack.as_present() else { continue };
                items.push(Item {
                    slot: slot.index(),
                    kind: format!("{:?}", data.kind),
                    name: data.get_component::<CustomName>().map(|name| name.name.to_string()).unwrap_or_default(),
                    lore: data.get_component::<Lore>().map(|lore| lore.lines.iter().map(ToString::to_string).collect()).unwrap_or_default(),
                    styled: format!("{:?} {:?}", data.get_component::<CustomName>(), data.get_component::<Enchantments>()),
                });
            }
            handle.send_close();
            pause(300).await;
            return items;
        }
        panic!("{} could not open the container at {pos:?}", self.name);
    }

    /// The entities of this kind, such as `Sheep`, that the bot can see, nearest first.
    pub fn mobs(&self, kind: &str) -> Vec<Mob> {
        let found = self.client.nearest_entities_by::<&EntityKindComponent, ()>(|found: &EntityKindComponent| format!("{:?}", found.0) == kind);
        let seen = self.seen.lock().unwrap();
        let mut mobs = Vec::new();
        for entity in found.expect("the bot's world").iter() {
            let Ok(position) = entity.position() else { continue };
            let id = entity.minecraft_id().map(|id| id.0).unwrap_or_default();
            mobs.push(Mob {
                position,
                baby: entity.get_component::<AbstractAgeableBaby>().is_some_and(|baby| baby.0),
                name: entity.get_component::<EntityName>().and_then(|name| name.0.as_ref().map(|name| name.to_string())).unwrap_or_default(),
                data: seen.entity_data.get(&id).cloned().unwrap_or_default(),
            });
        }
        mobs
    }

    /// Waits a moment for the server to catch up.
    pub async fn pause(&self, ms: u64) {
        pause(ms).await;
    }
}

impl Panel {
    /// The item whose name contains this.
    pub fn item(&self, name: &str) -> &Item {
        self.items.iter().find(|item| item.name.contains(name)).unwrap_or_else(|| {
            let names: Vec<&str> = self.items.iter().map(|item| item.name.as_str()).filter(|name| !name.trim().is_empty()).collect();
            panic!("panel {:?} has no item called {name:?}. It has: {names:?}", self.title)
        })
    }

    pub fn has(&self, name: &str) -> bool {
        self.items.iter().any(|item| item.name.contains(name))
    }

    pub fn click(&self, name: &str) {
        let slot = self.item(name).slot;
        println!("  clicks {name:?} in slot {slot}");
        self.handle.left_click(slot);
    }

    /// Clicks this one, where several have the same name.
    pub fn click_item(&self, item: &Item) {
        self.handle.left_click(item.slot);
    }

    pub fn right_click(&self, name: &str) {
        self.handle.right_click(self.item(name).slot);
    }

    pub fn shift_click(&self, name: &str) {
        self.handle.shift_click(self.item(name).slot);
    }

    pub fn close(&self) {
        self.handle.send_close();
    }
}
