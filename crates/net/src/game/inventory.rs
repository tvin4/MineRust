//! The player inventory the game thread owns (РЁР°Рі 24a).
//!
//! The vanilla player inventory is a 46-slot menu (`0` crafting result,
//! `1..=4` the 2Г—2 grid, `5..=8` armor, `9..=35` main, `36..=44` hotbar,
//! `45` offhand). РЁР°Рі 24a stores every slot, because one packet
//! (`set_creative_mode_slot`) can name any of them, while the save writes only
//! the hotbar (РЁР°Рі 24d).
//!
//! SOURCE: the S24a/S17 vanilla traces (`docs/BLOCK-PLACING.md` В§2, В§5).
//! The join `container_set_content` carries 46 slots and window state id `1`;
//! a creative pick puts the item into the first empty hotbar slot from `36`,
//! sends `set_held_slot` first and then `container_set_slot` with the next
//! state id. Slot numbering is the vanilla menu numbering (the same values the
//! traces carry).
//!
//! Component bytes of a stack are kept verbatim by [`protocol::ItemStack`];
//! this module never inspects them. A stack with components is not written to
//! the player file (РЁР°Рі 24d debt: the NBT form of a component is not modelled).

use protocol::{ContainerClick, HashedStack, ItemStack};
use tracing::debug;

use data::{ItemInfo, Recipes, RegistryIds};
use playerdata::SavedItem;

/// Slots of the player-inventory menu.
pub const SLOT_COUNT: usize = 46;
/// First slot of the hotbar (`36`).
pub const HOTBAR_START: i16 = 36;
/// Last slot of the hotbar (`44`).
pub const HOTBAR_END: i16 = 44;
/// First slot of the main inventory (`9`).
pub const MAIN_START: i16 = 9;
/// Last slot of the main inventory (`35`).
pub const MAIN_END: i16 = 35;
/// Number of hotbar slots (`9`).
pub const HOTBAR_SLOTS: i16 = 9;
/// The registry the creative item ids belong to.
pub const ITEM_REGISTRY: &str = "minecraft:item";

/// What a creative pick changed, in the order the answer must be sent.
#[derive(Debug, Clone, PartialEq)]
pub struct PickResult {
    /// Selected hotbar slot (`0..=8`); the answer starts with
    /// `set_held_slot` of this value.
    pub held: i32,
    /// New slot content to announce after `set_held_slot`, if the item had to
    /// be added: `(menu slot, state id)`.
    pub added: Option<(i16, i32)>,
}

/// The 46 menu slots, the selected hotbar slot and the window state counter.
#[derive(Debug, Clone)]
pub struct Inventory {
    slots: Vec<ItemStack>,
    selected: i32,
    state_id: i32,
    /// The stack held on the cursor. The server keeps it but, per the S31
    /// trace, sends no `set_cursor_item` in these paths.
    cursor: ItemStack,
    /// The slots as the client last saw them. A click packet carries the
    /// client's hashed predictions; before applying the click the predicted
    /// slots are copied here, so the answer only carries the slots the server
    /// changed and the client did not predict (step 40b's S31 trace sent a
    /// single result-slot update per craft).
    remote: Vec<ItemStack>,
}

/// Crafting result slot of the player menu.
pub const RESULT_SLOT: i16 = 0;
/// First crafting-grid slot of the player menu.
pub const GRID_START: i16 = 1;
/// Last crafting-grid slot of the player menu.
pub const GRID_END: i16 = 4;

/// What one container click changed, in the order the answers must be sent.
#[derive(Debug, Clone, PartialEq)]
pub enum ClickOutcome {
    /// Nothing changed on the server and no state update is due.
    Unchanged,
    /// The named slots changed: `container_set_slot` each, with the new state.
    Synced {
        /// New window state id.
        state_id: i32,
        /// Changed slots with their new stacks.
        slots: Vec<(i16, ItemStack)>,
    },
    /// The client's state id did not match (or too much changed): resend the
    /// whole window and the cursor.
    Resync {
        /// Window state id to echo.
        state_id: i32,
        /// All menu slots.
        slots: Vec<ItemStack>,
        /// The carried stack.
        cursor: ItemStack,
    },
}

impl Default for Inventory {
    fn default() -> Self {
        Self::empty()
    }
}

impl Inventory {
    /// The stack held on the cursor (server model).
    pub fn cursor(&self) -> &ItemStack {
        &self.cursor
    }

    /// Applies one serverbound `container_click` and returns the answer to
    /// send (РЁР°Рі 41). Vanilla's shape: if the client's state id matches, the
    /// predicted slots are marked as seen, the click is applied, the crafting
    /// result is recomputed, and only the slots that still differ are sent
    /// (a single result-slot update for a craft, as the S31 trace shows).
    pub fn click(
        &mut self,
        click: &ContainerClick,
        items: &ItemInfo,
        recipes: Option<&Recipes>,
    ) -> ClickOutcome {
        if click.window != 0 {
            return ClickOutcome::Unchanged;
        }
        if click.state_id != self.state_id {
            return ClickOutcome::Resync {
                state_id: self.state_id,
                slots: self.slots.clone(),
                cursor: self.cursor.clone(),
            };
        }
        for (slot, hashed) in &click.changed {
            if (0..SLOT_COUNT as i16).contains(slot) {
                if let Some(remote) = self.remote.get_mut(usize::from(*slot as u16)) {
                    *remote = hashed_stack(*hashed);
                }
            }
        }
        let grid_before: [ItemStack; 4] = [
            self.slots[usize::from(GRID_START as u16)].clone(),
            self.slots[usize::from(GRID_START as u16) + 1].clone(),
            self.slots[usize::from(GRID_START as u16) + 2].clone(),
            self.slots[usize::from(GRID_START as u16) + 3].clone(),
        ];
        match click.mode {
            ContainerClick::MODE_PICKUP => self.pickup(click.slot, click.button, items, recipes),
            ContainerClick::MODE_QUICK_MOVE => self.quick_move(click.slot, items, recipes),
            ContainerClick::MODE_SWAP => self.swap_with_hotbar(click.slot, click.button),
            ContainerClick::MODE_THROW => self.throw(click.slot, click.button),
            ContainerClick::MODE_PICKUP_ALL => self.pickup_all(click.slot, items),
            // CLONE (creative) and QUICK_CRAFT (drag painting) are not in the
            // S31 trace; they are debts for a later step, not guessed.
            _ => {}
        }
        // Observed in the S31 trace: whenever the 2x2 grid changed, the server
        // sent a separate `container_set_slot` for slot 0 with the next state
        // id, even when the result value did not change; clicks that only moved
        // stacks sent nothing.
        let grid_changed = (0..4).any(|index| {
            let slot = usize::from(GRID_START as u16) + index;
            !same_stack(&self.slots[slot], &grid_before[index])
        });
        let force_result = if recipes.is_some() && grid_changed {
            self.refresh_result(recipes);
            true
        } else {
            false
        };
        self.broadcast(force_result)
    }

    /// Recomputes the crafting result slot from the 2Г—2 grid.
    fn refresh_result(&mut self, recipes: Option<&Recipes>) {
        let Some(recipes) = recipes else {
            return;
        };
        let grid = [
            slot_item(&self.slots, GRID_START),
            slot_item(&self.slots, GRID_START + 1),
            slot_item(&self.slots, GRID_START + 2),
            slot_item(&self.slots, GRID_START + 3),
        ];
        let next = match recipes.matching(&grid) {
            Some(recipe) => ItemStack::new(recipe.result_item, recipe.result_count),
            None => ItemStack::empty(),
        };
        self.slots[usize::from(RESULT_SLOT as u16)] = next;
    }

    fn pickup(&mut self, slot: i16, button: i8, items: &ItemInfo, recipes: Option<&Recipes>) {
        let Some(index) = self.slot_index(slot) else {
            return;
        };
        if slot == RESULT_SLOT {
            self.take_result(button, items, recipes);
            return;
        }
        let stack = self.slots[index].clone();
        if self.cursor.is_empty() {
            if stack.is_empty() {
                return;
            }
            if button == 0 {
                self.slots[index] = ItemStack::empty();
                self.cursor = stack;
            } else {
                let take = (stack.count + 1) / 2;
                self.slots[index].count = stack.count - take;
                if self.slots[index].count <= 0 {
                    self.slots[index] = ItemStack::empty();
                }
                self.cursor = with_count(&stack, take);
            }
            return;
        }
        if stack.is_empty() {
            if button == 0 {
                self.slots[index] = self.cursor.clone();
                self.cursor = ItemStack::empty();
            } else {
                self.slots[index] = with_count(&self.cursor, 1);
                self.cursor.count -= 1;
                if self.cursor.count <= 0 {
                    self.cursor = ItemStack::empty();
                }
            }
            return;
        }
        if same_stack(&self.cursor, &stack) {
            let max = items.max_stack(self.cursor.item);
            if button == 0 {
                let room = max - stack.count;
                let moved = room.min(self.cursor.count);
                if moved > 0 {
                    self.slots[index].count += moved;
                    self.cursor.count -= moved;
                    if self.cursor.count <= 0 {
                        self.cursor = ItemStack::empty();
                    }
                }
            } else if stack.count < max {
                self.slots[index].count += 1;
                self.cursor.count -= 1;
                if self.cursor.count <= 0 {
                    self.cursor = ItemStack::empty();
                }
            }
            return;
        }
        if button == 0 {
            self.slots[index] = self.cursor.clone();
            self.cursor = stack;
        }
    }

    /// Takes the crafting result: the whole result goes to the cursor (or a
    /// matching cursor stack) and one ingredient is consumed from each grid
    /// slot. `[РіРёРїРѕС‚РµР·Р°]`: the traced 2Г—2 recipes craft one result per take.
    fn take_result(&mut self, _button: i8, items: &ItemInfo, recipes: Option<&Recipes>) {
        let result = self.slots[usize::from(RESULT_SLOT as u16)].clone();
        if result.is_empty() {
            return;
        }
        if !self.cursor.is_empty() && !same_stack(&self.cursor, &result) {
            return;
        }
        let max = items.max_stack(result.item);
        if self.cursor.count + result.count > max {
            return;
        }
        self.cursor = with_count(&result, self.cursor.count + result.count);
        self.consume_grid();
        self.refresh_result(recipes);
    }

    fn consume_grid(&mut self) {
        for slot in GRID_START..=GRID_END {
            let index = usize::from(slot as u16);
            if self.slots[index].is_empty() {
                continue;
            }
            self.slots[index].count -= 1;
            if self.slots[index].count <= 0 {
                self.slots[index] = ItemStack::empty();
            }
        }
    }

    /// Closes the player inventory window: the crafting grid goes back to the
    /// hotbar and main inventory, and the result slot is cleared. Items that do
    /// not fit stay in the grid instead of being lost; the S31 trace closed an
    /// empty grid, so the full-inventory case is `unverified` (the vanilla
    /// drop is stage S1/S2).
    ///
    /// SOURCE: the s45close vanilla trace. A non-empty grid answered three
    /// `container_set_slot` rows (result 0, grid 1 and the destination 36) with
    /// the states 4, 5 and 6; an empty grid answered nothing (the S31 trace).
    /// The log returned to menu slot 36, the first hotbar slot, which is the
    /// order [`Self::add_to_player`] uses.
    pub fn close_grid(&mut self, items: &ItemInfo) -> ClickOutcome {
        for slot in GRID_START..=GRID_END {
            let index = usize::from(slot as u16);
            if self.slots[index].is_empty() {
                continue;
            }
            let stack = self.slots[index].clone();
            let leftover = self.add_to_player(&stack, items);
            self.slots[index] = leftover.unwrap_or_else(ItemStack::empty);
        }
        self.slots[usize::from(RESULT_SLOT as u16)] = ItemStack::empty();
        self.broadcast(false)
    }

    /// Adds `stack` to the player's hotbar then main inventory, merging into
    /// matching stacks first and then filling the first empty slot. The s45close
    /// vanilla trace returned a closed grid log to menu slot 36 (the first
    /// hotbar slot), not to the first main slot, so the hotbar is scanned first.
    fn add_to_player(&mut self, stack: &ItemStack, items: &ItemInfo) -> Option<ItemStack> {
        let max = items.max_stack(stack.item);
        let mut remaining = stack.count;
        let mut order: Vec<i16> = Vec::with_capacity(36);
        order.extend(HOTBAR_START..=HOTBAR_END);
        order.extend(MAIN_START..=MAIN_END);
        for slot in &order {
            if remaining <= 0 {
                break;
            }
            let index = usize::from(*slot as u16);
            let target = &mut self.slots[index];
            if target.is_empty() || !same_stack(target, stack) {
                continue;
            }
            let room = max - target.count;
            let moved = room.min(remaining);
            target.count += moved;
            remaining -= moved;
        }
        for slot in &order {
            if remaining <= 0 {
                break;
            }
            let index = usize::from(*slot as u16);
            if !self.slots[index].is_empty() {
                continue;
            }
            let moved = remaining.min(max);
            self.slots[index] = with_count(stack, moved);
            remaining -= moved;
        }
        if remaining <= 0 {
            None
        } else {
            Some(with_count(stack, remaining))
        }
    }

    fn quick_move(&mut self, slot: i16, items: &ItemInfo, recipes: Option<&Recipes>) {
        let Some(index) = self.slot_index(slot) else {
            return;
        };
        if slot == RESULT_SLOT {
            // Observed in the S31 trace: a quick-move of the result puts it into the
            // highest empty slot of 9..44 (the trace put the planks into menu
            // slot 44 with 38..43 empty), so the scan runs backwards. Craft
            // until the grid empties or nothing more fits.
            for _ in 0..64 {
                self.refresh_result(recipes);
                let result = self.slots[usize::from(RESULT_SLOT as u16)].clone();
                if result.is_empty() {
                    break;
                }
                if !self.move_from(index, MAIN_START, HOTBAR_END, true, items) {
                    break;
                }
                self.consume_grid();
            }
            return;
        }
        if (GRID_START..=GRID_END).contains(&slot) {
            self.move_from(index, MAIN_START, HOTBAR_END, false, items);
            return;
        }
        if (MAIN_START..=MAIN_END).contains(&slot) {
            self.move_from(index, HOTBAR_START, HOTBAR_END, false, items);
            return;
        }
        if (HOTBAR_START..=HOTBAR_END).contains(&slot) {
            self.move_from(index, MAIN_START, MAIN_END, false, items);
        }
    }

    /// Moves as much of the stack at `index` as fits into `start..=end`;
    /// returns whether anything moved.
    fn move_from(
        &mut self,
        index: usize,
        start: i16,
        end: i16,
        reverse: bool,
        items: &ItemInfo,
    ) -> bool {
        let stack = self.slots[index].clone();
        if stack.is_empty() {
            return false;
        }
        let leftover = self.move_into(&stack, start, end, reverse, items);
        match leftover {
            None => {
                self.slots[index] = ItemStack::empty();
                true
            }
            Some(left) => {
                let moved = left.count != stack.count;
                self.slots[index] = left;
                moved
            }
        }
    }

    /// Merges `stack` into matching slots then empty slots in `start..=end`
    /// (scanned backwards when `reverse`). Returns the remainder, or `None`
    /// when everything was placed.
    fn move_into(
        &mut self,
        stack: &ItemStack,
        start: i16,
        end: i16,
        reverse: bool,
        items: &ItemInfo,
    ) -> Option<ItemStack> {
        let max = items.max_stack(stack.item);
        let mut remaining = stack.count;
        let mut order: Vec<i16> = (start..=end).collect();
        if reverse {
            order.reverse();
        }
        for slot in &order {
            if remaining <= 0 {
                break;
            }
            let index = usize::from(*slot as u16);
            let target = &mut self.slots[index];
            if target.is_empty() || !same_stack(target, stack) {
                continue;
            }
            let room = max - target.count;
            let moved = room.min(remaining);
            target.count += moved;
            remaining -= moved;
        }
        for slot in &order {
            if remaining <= 0 {
                break;
            }
            let index = usize::from(*slot as u16);
            if !self.slots[index].is_empty() {
                continue;
            }
            let moved = remaining.min(max);
            self.slots[index] = with_count(stack, moved);
            remaining -= moved;
        }
        if remaining <= 0 {
            None
        } else {
            Some(with_count(stack, remaining))
        }
    }

    fn swap_with_hotbar(&mut self, slot: i16, button: i8) {
        // Vanilla's SWAP button is a hotbar index 0..=8 (menu slots 36..=44)
        // or 40 for the offhand (menu slot 45, Шаг 70c).
        let other = if button == 40 {
            45
        } else if (0..HOTBAR_SLOTS as i8).contains(&button) {
            HOTBAR_START + i16::from(button)
        } else {
            if slot == ContainerClick::OUTSIDE_SLOT {
                // Swapping with the cursor is not traced; debt.
            }
            return;
        };
        let Some(index) = self.slot_index(slot) else {
            return;
        };
        let Some(other_index) = self.slot_index(other) else {
            return;
        };
        if index == other_index {
            return;
        }
        self.slots.swap(index, other_index);
    }

    fn throw(&mut self, slot: i16, button: i8) {
        // The inventory side of a throw (drop and pickup are stage S1/S2).
        // TODO(S1/S2): spawn the item entity; this step only removes the stack.
        // Both buttons are verified by the S31 records (step 43b.3): button 0
        // drops exactly one item (slot 9 keeps 1), button 1 clears the stack
        // (slot 9 empty).
        // Шаг 70c: vanilla's THROW needs an empty cursor; with a stack on the
        // cursor the click does nothing (it used to drop the cursor stack).
        if !self.cursor.is_empty() {
            return;
        }
        let take = |stack: &mut ItemStack| {
            if stack.is_empty() {
                return;
            }
            if button == 0 {
                stack.count -= 1;
                if stack.count <= 0 {
                    *stack = ItemStack::empty();
                }
            } else {
                *stack = ItemStack::empty();
            }
        };
        if let Some(index) = self.slot_index(slot) {
            take(&mut self.slots[index]);
        }
    }

    fn pickup_all(&mut self, slot: i16, items: &ItemInfo) {
        if self.cursor.is_empty() {
            return;
        }
        let Some(index) = self.slot_index(slot) else {
            return;
        };
        if !self.slots[index].is_empty() {
            return;
        }
        let max = items.max_stack(self.cursor.item);
        for other in 0..SLOT_COUNT {
            if self.cursor.count >= max {
                break;
            }
            if other == index {
                continue;
            }
            let stack = &self.slots[other];
            if stack.is_empty() || !same_stack(stack, &self.cursor) {
                continue;
            }
            let moved = (max - self.cursor.count).min(stack.count);
            self.cursor.count += moved;
            self.slots[other].count -= moved;
            if self.slots[other].count <= 0 {
                self.slots[other] = ItemStack::empty();
            }
        }
    }

    fn slot_index(&self, slot: i16) -> Option<usize> {
        if (0..SLOT_COUNT as i16).contains(&slot) {
            Some(usize::from(slot as u16))
        } else {
            None
        }
    }

    /// Compares the model with the client's last-seen slots and builds the
    /// answer.
    fn broadcast(&mut self, force_result_slot: bool) -> ClickOutcome {
        let mut changed: Vec<(i16, ItemStack)> = Vec::new();
        for slot in 0..SLOT_COUNT {
            let slot_id = slot as i16;
            if force_result_slot && slot_id == RESULT_SLOT {
                continue;
            }
            if !same_stack(&self.slots[slot], &self.remote[slot]) {
                changed.push((slot_id, self.slots[slot].clone()));
            }
        }
        if changed.is_empty() && !force_result_slot {
            return ClickOutcome::Unchanged;
        }
        if changed.len() > SLOT_COUNT / 2 {
            self.remote = self.slots.clone();
            return ClickOutcome::Resync {
                state_id: self.state_id,
                slots: self.slots.clone(),
                cursor: self.cursor.clone(),
            };
        }
        let mut sent = Vec::new();
        if force_result_slot {
            let result = self.slots[usize::from(RESULT_SLOT as u16)].clone();
            self.remote[usize::from(RESULT_SLOT as u16)] = result.clone();
            sent.push((RESULT_SLOT, result));
        }
        for (slot, stack) in changed {
            self.remote[usize::from(slot as u16)] = stack.clone();
            sent.push((slot, stack));
        }
        // Observed in the s45close vanilla trace: the window state id advances
        // once per sent slot (closing a non-empty grid answered slots 0, 1 and
        // 36 with the states 4, 5 and 6), so the answer carries the id of its
        // first slot and the model keeps the last.
        let first_state = self.state_id.wrapping_add(1);
        self.state_id = self.state_id.wrapping_add(sent.len() as i32);
        ClickOutcome::Synced {
            state_id: first_state,
            slots: sent,
        }
    }
}

/// Whether two stacks are the same item with the same components.
pub fn same_stack(a: &ItemStack, b: &ItemStack) -> bool {
    (a.is_empty() && b.is_empty())
        || (!a.is_empty() && !b.is_empty() && a.item == b.item && a.components == b.components)
}

/// A copy of `stack` with a different count; empty at zero.
fn with_count(stack: &ItemStack, count: i32) -> ItemStack {
    if count <= 0 {
        return ItemStack::empty();
    }
    ItemStack {
        count,
        item: stack.item,
        components: stack.components.clone(),
    }
}

/// The item id of a menu slot, or `None` when empty.
fn slot_item(slots: &[ItemStack], slot: i16) -> Option<i32> {
    let index = usize::from(slot as u16);
    slots
        .get(index)
        .filter(|stack| !stack.is_empty())
        .map(|stack| stack.item)
}

/// The client's hashed prediction as a component-free stack (only used for
/// the remote comparison; a damaged tool loses its components here and will
/// be re-sent, which is safe).
fn hashed_stack(hashed: HashedStack) -> ItemStack {
    if hashed.is_empty() {
        ItemStack::empty()
    } else {
        ItemStack::new(hashed.item, hashed.count)
    }
}

/// Menu slot в†’ player-file slot, or `None` for the crafting grid/result
/// (РЁР°Рі 42a: `0..=8` hotbar, `9..=35` main, `100..=103` armor, `-106` offhand).
pub fn menu_to_file_slot(menu: i16) -> Option<i32> {
    match menu {
        36..=44 => Some(i32::from(menu - 36)),
        9..=35 => Some(i32::from(menu)),
        5..=8 => Some(100 + i32::from(menu - 5)),
        45 => Some(-106),
        _ => None,
    }
}

/// Player-file slot в†’ menu slot, the inverse of [`menu_to_file_slot`].
pub fn file_slot_to_menu(file: i32) -> Option<i16> {
    match file {
        0..=8 => Some(36 + file as i16),
        9..=35 => Some(file as i16),
        100..=103 => Some(5 + (file - 100) as i16),
        -106 => Some(45),
        _ => None,
    }
}

/// Reads an unsigned LEB128 number, returning `(value, bytes used)`. Used for
/// the length and the value of the `minecraft:damage` component.
fn read_leb128(bytes: &[u8]) -> Option<(i32, usize)> {
    let mut value = 0i32;
    let mut shift = 0u32;
    let mut index = 0usize;
    while index < bytes.len() && shift < 35 {
        let byte = bytes[index];
        index += 1;
        value |= i32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some((value, index));
        }
        shift += 7;
    }
    None
}

/// `(damage, bytes used)` of a single `minecraft:damage` component at the head
/// of a component tail.
///
/// Two observed wire forms both name one added component (type id `3`) that is
/// removed by nothing:
/// * the vanilla client's `set_creative_mode_slot` (s45probe): `01 00 03 <len>
///   <LEB128 value>`, where `len` is the byte count of the value (damage 57 ->
///   `01 00 03 01 39`, damage 300 -> `01 00 03 02 ac 02`);
/// * the vanilla server's clientbound stack (s32 `/give` trace): `01 00 03
///   <LEB128 value>`, without the length (damage 57 -> `01 00 03 39`).
pub(crate) fn damage_value(components: &[u8]) -> Option<(i32, usize)> {
    if components.len() < 4 || components[0] != 1 || components[1] != 0 || components[2] != 3 {
        return None;
    }
    // Serverbound form: a length-prefixed value byte string.
    if let Some((length, length_bytes)) = read_leb128(&components[3..]) {
        let start = 3 + length_bytes;
        if let Ok(length) = usize::try_from(length) {
            if length > 0 {
                if let Some(end) = start.checked_add(length) {
                    if end <= components.len() {
                        if let Some((value, used)) = read_leb128(&components[start..end]) {
                            if used == length {
                                return Some((value, end));
                            }
                        }
                    }
                }
            }
        }
    }
    // Canonical clientbound form: a bare value.
    let (value, used) = read_leb128(&components[3..])?;
    Some((value, 3 + used))
}

/// `(damage, raw hex)` of a network component tail. A tail of `00 00` has no
/// components; a tail that is exactly one `minecraft:damage` (either wire form
/// of [`damage_value`]) becomes the number; anything else is kept raw so it is
/// not lost (РЁР°Рі 42a).
fn component_facts(components: &[u8]) -> (Option<i32>, Option<String>) {
    if components.is_empty() || components == [0, 0] {
        return (None, None);
    }
    if let Some((value, used)) = damage_value(components) {
        if used == components.len() {
            return (Some(value), None);
        }
    }
    (None, Some(encode_hex(components)))
}

/// The clientbound component tail of a single `minecraft:damage` (type id 3),
/// in the vanilla server's form: `01 00 03 <LEB128 N>` (one added component,
/// nothing removed, e.g. damage 57 -> `01 00 03 39`). The s32 trace carries
/// this form; the client decodes it and shows the durability.
pub(crate) fn damage_components(damage: i32) -> Vec<u8> {
    let mut bytes = vec![1, 0, 3];
    let mut value = damage;
    loop {
        let mut byte = (value as u8) & 0x7f;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        bytes.push(byte);
        if value == 0 {
            break;
        }
    }
    bytes
}

/// The `minecraft:damage` of a stack, if it carries one (Шаг 58b).
pub(crate) fn stack_damage(stack: &ItemStack) -> Option<i32> {
    damage_value(&stack.components).map(|(damage, _)| damage)
}

/// A copy of `stack` whose `minecraft:damage` is `damage` (Шаг 58b tool wear).
pub(crate) fn stack_with_damage(stack: &ItemStack, damage: i32) -> ItemStack {
    let mut out = stack.clone();
    out.components = damage_components(damage);
    out
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let mut index = 0;
    while index < text.len() {
        out.push(u8::from_str_radix(&text[index..index + 2], 16).ok()?);
        index += 2;
    }
    Some(out)
}

impl Inventory {
    /// An empty inventory: all 46 slots air, slot 0 selected and the window
    /// state id `1` (the value the join `container_set_content` carries).
    pub fn empty() -> Self {
        let slots = vec![ItemStack::empty(); SLOT_COUNT];
        Self {
            remote: slots.clone(),
            slots,
            selected: 0,
            state_id: 1,
            cursor: ItemStack::empty(),
        }
    }

    /// Builds the inventory from a player file (РЁР°Рі 24d, extended РЁР°Рі 42a).
    ///
    /// File slot numbering: `0..=8` hotbar в†’ menu `36..=44`, `9..=35` main в†’
    /// menu `9..=35`, `100..=103` armor в†’ menu `5..=8`, `-106` offhand в†’ menu
    /// `45`. The crafting grid is not restored. An item the item registry does
    /// not know is skipped with a debug line instead of failing the join.
    pub fn from_saved(saved: &[SavedItem], items: Option<&RegistryIds>) -> Self {
        let mut inventory = Self::empty();
        let Some(items) = items else {
            if !saved.is_empty() {
                debug!("no item registry: the saved inventory is not restored");
            }
            return inventory;
        };
        for item in saved {
            let Some(menu_slot) = file_slot_to_menu(item.slot) else {
                continue;
            };
            let Some(id) = items.entry_id(ITEM_REGISTRY, &item.id) else {
                debug!(
                    item = %item.id,
                    "a saved item is not in the item registry, skipped"
                );
                continue;
            };
            let mut stack = ItemStack::new(id, item.count);
            if let Some(raw) = &item.raw_components {
                if let Some(bytes) = decode_hex(raw) {
                    stack.components = bytes;
                }
            } else if let Some(damage) = item.damage {
                stack.components = damage_components(damage);
            }
            let index = usize::from(menu_slot as u16);
            if let Some(target) = inventory.slots.get_mut(index) {
                *target = stack;
            }
        }
        inventory.remote = inventory.slots.clone();
        inventory
    }

    /// Every menu slot, in menu order.
    pub fn slots(&self) -> &[ItemStack] {
        &self.slots
    }

    /// The selected hotbar slot (`0..=8`).
    pub fn selected(&self) -> i32 {
        self.selected
    }

    /// The window state id the next `container_set_slot` must carry.
    pub fn state_id(&self) -> i32 {
        self.state_id
    }

    /// The stack in the selected hotbar slot.
    pub fn held(&self) -> &ItemStack {
        let index = usize::try_from(HOTBAR_START + self.selected as i16).unwrap_or(0);
        self.slots.get(index).unwrap_or(&self.slots[0])
    }

    /// The stack in one menu slot, or `None` outside `0..=45`.
    pub fn stack(&self, slot: i16) -> Option<&ItemStack> {
        if !(0..SLOT_COUNT as i16).contains(&slot) {
            return None;
        }
        self.slots.get(usize::from(slot as u16))
    }

    /// Selects a hotbar slot; `false` (and no change) outside `0..=8`, the
    /// way the S24a trace's ids are always valid.
    pub fn select(&mut self, slot: i16) -> bool {
        if !(0..HOTBAR_SLOTS).contains(&slot) {
            return false;
        }
        self.selected = i32::from(slot);
        true
    }

    /// Writes one creative slot (`set_creative_mode_slot`); `false` (and no
    /// change) for a menu slot outside `0..=45`.
    ///
    /// The trace has no clientbound answer to this packet, so the write is
    /// silent even when it clears a slot.
    pub fn set_creative(&mut self, slot: i16, stack: ItemStack) -> bool {
        if !(0..SLOT_COUNT as i16).contains(&slot) {
            return false;
        }
        let index = usize::from(slot as u16);
        if index >= self.slots.len() {
            return false;
        }
        // The client already has this stack (it sent it), and the trace has no
        // clientbound answer, so the remote copy moves with the model.
        self.slots[index] = stack.clone();
        if let Some(remote) = self.remote.get_mut(index) {
            *remote = stack;
        }
        true
    }

    /// Writes one slot and advances the window state id (Шаг 58b tool wear).
    ///
    /// Returns the new state id, or `None` for a slot outside `0..=45`.
    pub fn set_slot_state(&mut self, slot: i16, stack: ItemStack) -> Option<i32> {
        if !(0..SLOT_COUNT as i16).contains(&slot) {
            return None;
        }
        let index = usize::from(slot as u16);
        self.slots[index] = stack.clone();
        if let Some(remote) = self.remote.get_mut(index) {
            *remote = stack;
        }
        self.state_id = self.state_id.wrapping_add(1);
        Some(self.state_id)
    }

    /// The creative pick of one item (S17): select a hotbar slot that already
    /// holds it, otherwise add it to the first empty hotbar slot.
    ///
    /// The trace rule: an existing match sends only `set_held_slot`; a new
    /// item is put into the first empty hotbar slot (`36` first) and the
    /// answer is `set_held_slot` and then `container_set_slot`. When the hotbar
    /// is full the item goes to the first empty main slot; when the whole
    /// inventory is full the selected slot is overwritten.
    // TODO(24a): the full-hotbar case is not in any trace. Vanilla's exact
    // choice (main slot without selecting it, or the selected slot) is
    // unknown; the S17 trace only shows an empty hotbar being filled.
    pub fn pick(&mut self, stack: ItemStack) -> PickResult {
        if let Some(hotbar) = self.find_hotbar_match(&stack) {
            self.selected = i32::from(hotbar - HOTBAR_START);
            return PickResult {
                held: self.selected,
                added: None,
            };
        }
        let slot = self
            .first_empty(HOTBAR_START, HOTBAR_END)
            .or_else(|| self.first_empty(MAIN_START, MAIN_END))
            .unwrap_or(HOTBAR_START + self.selected as i16);
        let index = usize::from(slot as u16);
        self.slots[index] = stack;
        if let Some(remote) = self.remote.get_mut(index) {
            *remote = self.slots[index].clone();
        }
        if (HOTBAR_START..=HOTBAR_END).contains(&slot) {
            self.selected = i32::from(slot - HOTBAR_START);
        }
        self.state_id = self.state_id.wrapping_add(1);
        PickResult {
            held: self.selected,
            added: Some((slot, self.state_id)),
        }
    }

    /// Adds a whole stack to the player inventory, merging into a same-item
    /// stack with room first, otherwise the first empty slot (Шаг 55a).
    ///
    /// Returns the menu slot and the state id after the change, or `None` when
    /// the stack does not fit whole (partial pickup, Шаг 55c).
    pub fn add_stack(&mut self, stack: &ItemStack, max_stack: i32) -> Option<(i16, i32)> {
        if stack.is_empty() {
            return None;
        }
        for slot in (HOTBAR_START..=HOTBAR_END).chain(MAIN_START..=MAIN_END) {
            let index = usize::from(slot as u16);
            let current = &mut self.slots[index];
            if !current.is_empty()
                && current.item == stack.item
                && current.components == stack.components
                && current.count < max_stack
                && max_stack - current.count >= stack.count
            {
                current.count += stack.count;
                let updated = current.clone();
                if let Some(remote) = self.remote.get_mut(index) {
                    *remote = updated;
                }
                self.state_id = self.state_id.wrapping_add(1);
                return Some((slot, self.state_id));
            }
        }
        if let Some(slot) = (HOTBAR_START..=HOTBAR_END)
            .chain(MAIN_START..=MAIN_END)
            .find(|slot| self.slots[usize::from(*slot as u16)].is_empty())
        {
            let index = usize::from(slot as u16);
            self.slots[index] = stack.clone();
            if let Some(remote) = self.remote.get_mut(index) {
                *remote = self.slots[index].clone();
            }
            self.state_id = self.state_id.wrapping_add(1);
            return Some((slot, self.state_id));
        }
        None
    }

    /// Fills existing same-item stacks with as much of `stack` as fits (Шаг
    /// 55c). Returns how many items were accepted and the `(slot, state id,
    /// resulting stack)` of every changed slot, in ascending slot order.
    pub fn add_partial(
        &mut self,
        stack: &ItemStack,
        max_stack: i32,
    ) -> (i32, Vec<(i16, i32, ItemStack)>) {
        let mut remaining = stack.count;
        let mut changed = Vec::new();
        if stack.is_empty() || remaining <= 0 {
            return (0, changed);
        }
        for slot in (HOTBAR_START..=HOTBAR_END).chain(MAIN_START..=MAIN_END) {
            if remaining <= 0 {
                break;
            }
            let index = usize::from(slot as u16);
            let current = &mut self.slots[index];
            if current.is_empty()
                || current.item != stack.item
                || current.components != stack.components
                || current.count >= max_stack
            {
                continue;
            }
            let room = max_stack - current.count;
            let taken = room.min(remaining);
            current.count += taken;
            remaining -= taken;
            let updated = current.clone();
            if let Some(remote) = self.remote.get_mut(index) {
                *remote = updated.clone();
            }
            self.state_id = self.state_id.wrapping_add(1);
            changed.push((slot, self.state_id, updated));
        }
        (stack.count - remaining, changed)
    }

    /// Hotbar index (`0..=8`) of a slot holding the same item as `stack`.
    ///
    /// Vanilla matches the item and its components; the traces only carry
    /// component-free stacks, so the component bytes must be equal too.
    fn find_hotbar_match(&self, stack: &ItemStack) -> Option<i16> {
        (HOTBAR_START..=HOTBAR_END).find(|slot| {
            let current = &self.slots[usize::from(*slot as u16)];
            !current.is_empty()
                && current.item == stack.item
                && current.components == stack.components
        })
    }

    /// First empty menu slot in `start..=end`, if any.
    fn first_empty(&self, start: i16, end: i16) -> Option<i16> {
        (start..=end).find(|slot| self.slots[usize::from(*slot as u16)].is_empty())
    }

    /// The non-empty stacks of every stored slot, in the player-file slot space,
    /// for the save (РЁР°Рі 24d, extended РЁР°Рі 42a).
    ///
    /// The crafting grid and its result are not stored. `minecraft:damage` is
    /// written as the vanilla `components` compound; any other component is
    /// kept as hex under `minerust_raw_components` by [`SavedItem`], so nothing
    /// is lost. A stack the item registry cannot name is skipped (logged).
    pub fn saved_slots(&self, items: Option<&RegistryIds>) -> Vec<SavedItem> {
        let mut saved = Vec::new();
        let Some(items) = items else {
            return saved;
        };
        for menu_slot in 0..SLOT_COUNT as i16 {
            let Some(file_slot) = menu_to_file_slot(menu_slot) else {
                continue;
            };
            let stack = &self.slots[usize::from(menu_slot as u16)];
            if stack.is_empty() {
                continue;
            }
            let Some(name) = items.entry_name(ITEM_REGISTRY, stack.item) else {
                debug!(
                    item = stack.item,
                    slot = menu_slot,
                    "an inventory item has no registry name, not saved"
                );
                continue;
            };
            let (damage, raw_components) = component_facts(&stack.components);
            saved.push(SavedItem {
                slot: file_slot,
                count: stack.count,
                id: name.to_owned(),
                damage,
                raw_components,
            });
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The S17 report slice with the ids the trace carries.
    fn registries() -> RegistryIds {
        data::registries_from_json(
            r#"{"minecraft:item": {"entries": {
                "minecraft:stone": {"protocol_id": 1},
                "minecraft:ender_pearl": {"protocol_id": 20},
                "minecraft:dirt": {"protocol_id": 55},
                "minecraft:oak_planks": {"protocol_id": 63},
                "minecraft:oak_log": {"protocol_id": 163},
                "minecraft:glass": {"protocol_id": 231},
                "minecraft:oak_stairs": {"protocol_id": 515},
                "minecraft:stick": {"protocol_id": 1060}
            }}}"#,
        )
        .expect("valid registries report")
    }

    #[test]
    fn a_new_inventory_is_46_empty_slots_with_state_one() {
        let inventory = Inventory::empty();
        assert_eq!(inventory.slots().len(), SLOT_COUNT);
        assert!(inventory.slots().iter().all(ItemStack::is_empty));
        assert_eq!(inventory.selected(), 0);
        assert_eq!(inventory.state_id(), 1);
        assert!(inventory.held().is_empty());
    }

    #[test]
    fn a_creative_slot_is_written_and_cleared_silently() {
        let mut inventory = Inventory::empty();
        assert!(inventory.set_creative(36, ItemStack::new(1, 64)));
        assert_eq!(inventory.slots()[36].item, 1);
        assert_eq!(inventory.slots()[36].count, 64);
        // The state id is only moved by a reply that announces a change;
        // set_creative_mode_slot has no clientbound answer.
        assert_eq!(inventory.state_id(), 1);

        assert!(inventory.set_creative(36, ItemStack::empty()));
        assert!(inventory.slots()[36].is_empty());
        assert!(!inventory.set_creative(46, ItemStack::new(1, 1)));
        assert!(!inventory.set_creative(-1, ItemStack::new(1, 1)));
    }

    #[test]
    fn selecting_a_hotbar_slot_rejects_anything_outside_zero_to_eight() {
        let mut inventory = Inventory::empty();
        assert!(inventory.select(8));
        assert_eq!(inventory.selected(), 8);
        assert!(!inventory.select(9));
        assert!(!inventory.select(-1));
        assert_eq!(inventory.selected(), 8);
    }

    /// The S17 pick rule: a new item lands in the first empty hotbar slot and
    /// moves the state id; the same item again only selects its slot.
    #[test]
    fn a_pick_adds_to_the_first_empty_hotbar_slot_and_then_matches_it() {
        let mut inventory = Inventory::empty();
        let first = inventory.pick(ItemStack::new(1, 1));
        assert_eq!(
            first,
            PickResult {
                held: 0,
                added: Some((36, 2))
            }
        );
        assert_eq!(inventory.slots()[36].item, 1);

        let second = inventory.pick(ItemStack::new(231, 1));
        assert_eq!(
            second,
            PickResult {
                held: 1,
                added: Some((37, 3))
            }
        );
        assert_eq!(inventory.slots()[37].item, 231);

        // Stone is already in slot 36: only `set_held_slot` is sent, and the
        // state id does not move.
        let again = inventory.pick(ItemStack::new(1, 1));
        assert_eq!(
            again,
            PickResult {
                held: 0,
                added: None
            }
        );
        assert_eq!(inventory.state_id(), 3);
    }

    #[test]
    fn a_full_hotbar_falls_back_to_the_main_inventory() {
        let mut inventory = Inventory::empty();
        for slot in HOTBAR_START..=HOTBAR_END {
            inventory.set_creative(slot, ItemStack::new(1, 64));
        }
        let picked = inventory.pick(ItemStack::new(231, 1));
        assert_eq!(
            picked,
            PickResult {
                held: 0,
                added: Some((MAIN_START, 2))
            }
        );
        assert_eq!(inventory.slots()[MAIN_START as usize].item, 231);
    }

    #[test]
    fn the_saved_inventory_maps_all_slots_names_and_components() {
        let items = registries();
        let mut inventory = Inventory::from_saved(
            &[
                SavedItem {
                    slot: 0,
                    count: 64,
                    id: "minecraft:stone".to_owned(),
                    damage: None,
                    raw_components: None,
                },
                SavedItem {
                    slot: 4,
                    count: 1,
                    id: "minecraft:oak_stairs".to_owned(),
                    damage: None,
                    raw_components: None,
                },
                SavedItem {
                    slot: 2,
                    count: 1,
                    id: "minecraft:not_an_item".to_owned(),
                    damage: None,
                    raw_components: None,
                },
                SavedItem {
                    slot: 100,
                    count: 1,
                    id: "minecraft:stone".to_owned(),
                    damage: Some(57),
                    raw_components: None,
                },
                SavedItem {
                    slot: -106,
                    count: 2,
                    id: "minecraft:dirt".to_owned(),
                    damage: None,
                    raw_components: Some("01090100".to_owned()),
                },
            ],
            Some(&items),
        );
        assert_eq!(inventory.slots()[36].item, 1);
        assert_eq!(inventory.slots()[40].item, 515);
        assert!(
            inventory.slots()[38].is_empty(),
            "the unknown id is skipped"
        );
        assert_eq!(inventory.slots()[5].item, 1, "armor 100 -> menu 5");
        assert_eq!(inventory.slots()[5].components, damage_components(57));
        assert_eq!(inventory.slots()[45].item, 55, "offhand -106 -> menu 45");
        assert_eq!(inventory.slots()[45].components, vec![1, 9, 1, 0]);

        // The save keeps the same slots and components; the crafting grid is
        // not part of the file.
        inventory.set_creative(1, ItemStack::new(1, 1));
        let saved = inventory.saved_slots(Some(&items));
        assert!(saved
            .iter()
            .all(|item| file_slot_to_menu(item.slot).is_some_and(|menu| !(0..=4).contains(&menu))));
        let mut facts: Vec<(i32, i32, &str)> = saved
            .iter()
            .map(|item| (item.slot, item.count, item.id.as_str()))
            .collect();
        facts.sort_unstable();
        assert_eq!(
            facts,
            vec![
                (-106, 2, "minecraft:dirt"),
                (0, 64, "minecraft:stone"),
                (4, 1, "minecraft:oak_stairs"),
                (100, 1, "minecraft:stone"),
            ]
        );
        let armor = saved.iter().find(|item| item.slot == 100).expect("armor");
        assert_eq!(armor.damage, Some(57));
        let offhand = saved
            .iter()
            .find(|item| item.slot == -106)
            .expect("offhand");
        assert_eq!(offhand.raw_components.as_deref(), Some("01090100"));
    }

    #[test]
    fn the_component_tail_is_split_into_damage_and_raw_hex() {
        assert_eq!(component_facts(&[0, 0]), (None, None));
        // The clientbound form the server writes (s32 `/give` trace).
        assert_eq!(damage_components(1), vec![1, 0, 3, 0x01]);
        assert_eq!(damage_components(57), vec![1, 0, 3, 0x39]);
        assert_eq!(damage_components(300), vec![1, 0, 3, 0xac, 0x02]);
        assert_eq!(component_facts(&damage_components(57)), (Some(57), None));
        assert_eq!(component_facts(&damage_components(300)), (Some(300), None));
        // The serverbound form the client sends (s45probe): a length-prefixed
        // value. Both are one `minecraft:damage` and become the number.
        assert_eq!(component_facts(&[1, 0, 3, 1, 0x01]), (Some(1), None));
        assert_eq!(component_facts(&[1, 0, 3, 1, 0x0a]), (Some(10), None));
        assert_eq!(component_facts(&[1, 0, 3, 1, 0x39]), (Some(57), None));
        assert_eq!(
            component_facts(&[1, 0, 3, 2, 0x80, 0x01]),
            (Some(128), None)
        );
        assert_eq!(
            component_facts(&[1, 0, 3, 2, 0xac, 0x02]),
            (Some(300), None)
        );
        // A truncated length is not a damage component.
        assert_eq!(
            component_facts(&[1, 0, 3, 2, 0xac]),
            (None, Some("01000302ac".to_owned()))
        );
        // A component that is not damage is kept raw.
        assert_eq!(
            component_facts(&[1, 9, 1, 0]),
            (None, Some("01090100".to_owned()))
        );
        assert_eq!(menu_to_file_slot(36), Some(0));
        assert_eq!(menu_to_file_slot(5), Some(100));
        assert_eq!(menu_to_file_slot(45), Some(-106));
        assert_eq!(menu_to_file_slot(0), None);
        assert_eq!(file_slot_to_menu(100), Some(5));
        assert_eq!(file_slot_to_menu(-106), Some(45));
    }

    fn item_info() -> ItemInfo {
        ItemInfo::parse(
            r#"{"entries": {
                "minecraft:stone": {"id": 1, "max_stack": 64, "max_damage": 0},
                "minecraft:ender_pearl": {"id": 20, "max_stack": 16, "max_damage": 0},
                "minecraft:oak_planks": {"id": 63, "max_stack": 64, "max_damage": 0},
                "minecraft:oak_log": {"id": 163, "max_stack": 64, "max_damage": 0},
                "minecraft:stick": {"id": 1060, "max_stack": 64, "max_damage": 0}
            }}"#,
            "test".to_owned(),
        )
        .expect("valid items report")
    }

    fn recipes() -> Recipes {
        Recipes::parse(
            r####"{
              "tags": {"minecraft:oak_logs": {"values": ["minecraft:oak_log"]}},
              "recipes": {
                "minecraft:oak_planks": {
                  "type": "minecraft:crafting_shapeless",
                  "ingredients": ["#minecraft:oak_logs"],
                  "result": {"count": 4, "id": "minecraft:oak_planks"}
                }
              }
            }"####,
            "test".to_owned(),
            &registries(),
        )
        .expect("valid recipe report")
    }

    fn hs(item: i32, count: i32) -> HashedStack {
        HashedStack { item, count }
    }

    fn click(
        state: i32,
        slot: i16,
        button: i8,
        mode: i32,
        changed: &[(i16, HashedStack)],
        carried: HashedStack,
    ) -> ContainerClick {
        ContainerClick {
            window: 0,
            state_id: state,
            slot,
            button,
            mode,
            changed: changed.to_vec(),
            carried,
        }
    }

    #[test]
    fn pickup_and_place_move_the_stack_through_the_cursor() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(36, ItemStack::new(1, 64));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                36,
                0,
                ContainerClick::MODE_PICKUP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert!(inventory.stack(36).expect("slot").is_empty());
        assert_eq!(inventory.cursor().item, 1);
        assert_eq!(inventory.cursor().count, 64);
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                9,
                0,
                ContainerClick::MODE_PICKUP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert!(inventory.cursor().is_empty());
        assert_eq!(inventory.stack(9).expect("slot").count, 64);
    }

    #[test]
    fn right_click_splits_a_stack_and_places_one() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(36, ItemStack::new(1, 64));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                36,
                1,
                ContainerClick::MODE_PICKUP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.cursor().count, 32);
        assert_eq!(inventory.stack(36).expect("slot").count, 32);
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                9,
                1,
                ContainerClick::MODE_PICKUP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.stack(9).expect("slot").count, 1);
        assert_eq!(inventory.cursor().count, 31);
    }

    #[test]
    fn quick_move_respects_the_stack_cap_and_the_target_region() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        // A full main stack of pearls and a hotbar stack with room for six.
        inventory.set_creative(9, ItemStack::new(20, 10));
        inventory.set_creative(36, ItemStack::new(20, 4));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                9,
                0,
                ContainerClick::MODE_QUICK_MOVE,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.stack(36).expect("slot").count, 14, "4 + 10");
        assert!(inventory.stack(9).expect("slot").is_empty());
    }

    #[test]
    fn swapping_with_a_hotbar_key_swaps_the_slots() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(9, ItemStack::new(63, 4));
        inventory.set_creative(41, ItemStack::new(1, 1));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                9,
                5,
                ContainerClick::MODE_SWAP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.stack(41).expect("hotbar").item, 63);
        assert_eq!(inventory.stack(9).expect("main").item, 1);
    }

    #[test]
    fn throwing_removes_one_or_the_whole_stack_from_the_inventory() {
        // The item entity itself is stage S1/S2; this checks the inventory side.
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(36, ItemStack::new(1, 10));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                36,
                0,
                ContainerClick::MODE_THROW,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.stack(36).expect("slot").count, 9);
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                36,
                1,
                ContainerClick::MODE_THROW,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert!(inventory.stack(36).expect("slot").is_empty());
    }

    /// Шаг 70c: SWAP button 40 exchanges the stack with the offhand (menu
    /// slot 45), not with a hotbar slot.
    #[test]
    fn swap_with_the_offhand_button_uses_slot_45() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(9, ItemStack::new(1, 3));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                9,
                40,
                ContainerClick::MODE_SWAP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.stack(45).expect("offhand").item, 1);
        assert!(inventory.stack(9).expect("main").is_empty());
    }

    /// Шаг 70c: THROW with a stack on the cursor does nothing (vanilla needs
    /// an empty cursor); it used to drop the cursor stack.
    #[test]
    fn a_throw_with_a_stack_on_the_cursor_does_nothing() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(9, ItemStack::new(1, 5));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                9,
                0,
                ContainerClick::MODE_PICKUP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.cursor().item, 1, "the stack is on the cursor");
        inventory.set_creative(10, ItemStack::new(1060, 2));
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                10,
                0,
                ContainerClick::MODE_THROW,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(
            inventory.stack(10).expect("slot").count,
            2,
            "the clicked slot is untouched"
        );
        assert_eq!(inventory.cursor().item, 1, "the cursor is untouched");
    }

    #[test]
    fn pickup_all_collects_matching_stacks_onto_the_cursor() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(9, ItemStack::new(1060, 1));
        inventory.set_creative(10, ItemStack::new(1060, 1));
        let state = inventory.state_id();
        // Cursor gets one stick, then the double click collects the other.
        inventory.click(
            &click(
                state,
                9,
                0,
                ContainerClick::MODE_PICKUP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        let state = inventory.state_id();
        inventory.click(
            &click(
                state,
                9,
                0,
                ContainerClick::MODE_PICKUP_ALL,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        assert_eq!(inventory.cursor().item, 1060);
        assert_eq!(inventory.cursor().count, 2);
        assert!(inventory.stack(10).expect("slot").is_empty());
    }

    #[test]
    fn a_stale_state_id_resyncs_the_whole_window() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        inventory.set_creative(36, ItemStack::new(1, 5));
        let outcome = inventory.click(
            &click(
                9999,
                36,
                0,
                ContainerClick::MODE_PICKUP,
                &[],
                HashedStack::EMPTY,
            ),
            &items,
            None,
        );
        match outcome {
            ClickOutcome::Resync {
                slots, state_id, ..
            } => {
                assert_eq!(state_id, inventory.state_id());
                assert_eq!(slots.len(), SLOT_COUNT);
                assert_eq!(slots[36].count, 5, "the model did not change");
            }
            other => panic!("expected a resync, got {other:?}"),
        }
    }

    /// The S31 click sequence, with the client's own hashed predictions: the
    /// only answers are the two result-slot updates (`planks x4` after the log
    /// enters the grid, empty after the quick-move crafts it away). This is the
    /// server side of the traced `container_set_slot` rows.
    #[test]
    fn the_s31_craft_sequence_sends_only_the_result_slot() {
        let items = item_info();
        let recipes = recipes();
        let mut inventory = Inventory::empty();
        inventory.set_creative(36, ItemStack::new(163, 4));

        let state = inventory.state_id();
        // #1 pick the four logs: the client predicts an empty slot 36.
        let first = inventory.click(
            &click(
                state,
                36,
                0,
                ContainerClick::MODE_PICKUP,
                &[(36, HashedStack::EMPTY)],
                hs(163, 4),
            ),
            &items,
            Some(&recipes),
        );
        assert_eq!(first, ClickOutcome::Unchanged);

        // #2 place one log into the 2x2 slot 1: the result slot is announced.
        let second = inventory.click(
            &click(
                state,
                1,
                1,
                ContainerClick::MODE_PICKUP,
                &[(1, hs(163, 1))],
                hs(163, 3),
            ),
            &items,
            Some(&recipes),
        );
        let ClickOutcome::Synced { state_id, slots } = second else {
            panic!("the craft must send the result slot, got {second:?}");
        };
        assert_eq!(state_id, state + 1);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].0, RESULT_SLOT);
        assert_eq!(slots[0].1.item, 63);
        assert_eq!(slots[0].1.count, 4);

        // #3 put the three logs back into slot 36: nothing to answer.
        let state = inventory.state_id();
        let third = inventory.click(
            &click(
                state,
                36,
                0,
                ContainerClick::MODE_PICKUP,
                &[(36, hs(163, 3))],
                HashedStack::EMPTY,
            ),
            &items,
            Some(&recipes),
        );
        assert_eq!(third, ClickOutcome::Unchanged);

        // #4 quick-move the result: the planks land in slot 44 (backwards
        // scan), the grid empties and the result slot is announced empty.
        let fourth = inventory.click(
            &click(
                state,
                RESULT_SLOT,
                0,
                ContainerClick::MODE_QUICK_MOVE,
                &[
                    (0, HashedStack::EMPTY),
                    (1, HashedStack::EMPTY),
                    (44, hs(63, 4)),
                ],
                HashedStack::EMPTY,
            ),
            &items,
            Some(&recipes),
        );
        let ClickOutcome::Synced { state_id, slots } = fourth else {
            panic!("the quick-move must announce the result slot, got {fourth:?}");
        };
        assert_eq!(state_id, state + 1);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].0, RESULT_SLOT);
        assert!(slots[0].1.is_empty());
        assert_eq!(inventory.stack(44).expect("hotbar").item, 63);
        assert_eq!(inventory.stack(44).expect("hotbar").count, 4);
        assert!(inventory.stack(1).expect("grid").is_empty());
    }

    /// Closing a non-empty grid returns the log to the first hotbar slot and
    /// announces the result, the grid slot and the destination, each with its
    /// own state id (the s45close vanilla trace: slots 0, 1, 36 with 4, 5, 6).
    #[test]
    fn closing_a_non_empty_grid_returns_it_to_the_hotbar() {
        let items = item_info();
        let mut inventory = Inventory::empty();
        // What the client last saw: the result slot held the planks and the grid
        // slot held the log from its own click prediction.
        inventory.set_creative(0, ItemStack::new(63, 4));
        inventory.set_creative(1, ItemStack::new(163, 1));
        let outcome = inventory.close_grid(&items);
        let ClickOutcome::Synced { state_id, slots } = outcome else {
            panic!("closing a non-empty grid must answer, got {outcome:?}");
        };
        assert_eq!(state_id, 2, "the first answer keeps the next state id");
        let answered: Vec<i16> = slots.iter().map(|(slot, _)| *slot).collect();
        assert_eq!(answered, vec![RESULT_SLOT, 1, 36]);
        assert_eq!(inventory.state_id(), 4, "three slots advance the state id");
        assert_eq!(inventory.stack(36).expect("hotbar").item, 163);
        assert!(inventory.stack(1).expect("grid").is_empty());
    }
}

/// `add_stack` merges/places a whole stack; `add_partial` fills a partial
/// stack (Шаг 55a/55c).
#[test]
fn pickup_adds_whole_or_partial_stacks() {
    let stack = ItemStack::new(1, 64);
    // Empty inventory: the first empty hotbar slot.
    let mut inventory = Inventory::empty();
    let (slot, _state) = inventory.add_stack(&stack, 64).expect("whole stack fits");
    assert_eq!(slot, HOTBAR_START);
    assert_eq!(inventory.slots[usize::from(slot as u16)].count, 64);

    // Full inventory except the last main slot with 32: the whole stack
    // does not fit, the partial fills that slot to 64 (7.8).
    let mut inventory = Inventory::empty();
    for slot in MAIN_START..=HOTBAR_END {
        inventory.slots[usize::from(slot as u16)] = ItemStack::new(2, 64);
    }
    inventory.slots[usize::from(MAIN_END as u16)] = ItemStack::new(1, 32);
    assert!(
        inventory.add_stack(&stack, 64).is_none(),
        "no room for the whole stack"
    );
    let (accepted, changed) = inventory.add_partial(&stack, 64);
    assert_eq!(accepted, 32);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].0, MAIN_END);
    assert_eq!(changed[0].2.count, 64);
}
