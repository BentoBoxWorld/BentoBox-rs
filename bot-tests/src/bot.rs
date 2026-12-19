//! A scripted player: joins the server and says what it saw.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use azalea::container::ContainerHandleRef;
use azalea::protocol::common::optional_nbt_tag::OptionalNbtTag;
use azalea::protocol::packets::game::{ClientboundGamePacket, ServerboundCustomClickAction};
use azalea::protocol::simdnbt::owned::{Nbt, NbtCompound};
use azalea::registry::data::Dialog;
use azalea::registry::Holder;
use azalea::registry::item::components::{CustomName, Lore};
use azalea::{Account, BlockPos, Client, Event, Vec3};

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

    /// Forgets the chat, action bars and dialogs seen so far.
    pub fn forget(&self) {
        let mut seen = self.seen.lock().unwrap();
        seen.chat.clear();
        seen.action_bar.clear();
        seen.dialogs.clear();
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
        let handle = self.client.get_inventory().ok()?;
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
        pause(500).await;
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

    pub fn right_click(&self, name: &str) {
        self.handle.right_click(self.item(name).slot);
    }

    pub fn shift_click(&self, name: &str) {
        self.handle.shift_click(self.item(name).slot);
    }

    pub fn close(&self) {
        self.handle.close();
    }
}
