use std::collections::{BTreeMap, HashSet};

use crate::models::{GridPosition, Item, Library};

// Bound imported coordinates before converting them into pixel coordinates.
pub const MAX_GRID_ROW: u32 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub item_id: String,
    pub position: GridPosition,
}

fn slot(position: GridPosition, columns: u32) -> usize {
    position.row as usize * columns.max(1) as usize + position.column as usize
}

pub fn position_at(index: usize, columns: u32) -> GridPosition {
    let columns = columns.max(1) as usize;
    GridPosition { column: (index % columns) as u32, row: (index / columns) as u32 }
}

pub fn ordered_items<'a>(library: &'a Library, category: &str) -> Vec<&'a Item> {
    let by_id: std::collections::HashMap<&str, &Item> = library.items.iter()
        .map(|item| (item.id.as_str(), item)).collect();
    let mut seen = HashSet::new();
    library.item_order.iter().filter_map(|id| by_id.get(id.as_str()).copied())
        .chain(library.items.iter())
        .filter(|item| item.category == category && seen.insert(item.id.as_str()))
        .collect()
}

pub fn arrange(items: &[&Item], columns: u32) -> Vec<Placement> {
    let columns = columns.max(1);
    let mut occupied = BTreeMap::new();
    let mut result = Vec::with_capacity(items.len());
    // Reserve saved positions before filling holes with newly added/legacy items.
    for item in items.iter().filter(|item| item.grid_position.is_some()) {
        let saved = item.grid_position.unwrap();
        let mut index = slot(GridPosition {
            column: saved.column.min(columns - 1), row: saved.row.min(MAX_GRID_ROW),
        }, columns);
        while occupied.contains_key(&index) { index += 1; }
        occupied.insert(index, item.id.clone());
    }
    let mut empty = 0;
    for item in items.iter().filter(|item| item.grid_position.is_none()) {
        while occupied.contains_key(&empty) { empty += 1; }
        occupied.insert(empty, item.id.clone());
        empty += 1;
    }
    for (index, item_id) in occupied {
        result.push(Placement { item_id, position: position_at(index, columns) });
    }
    result
}

pub fn first_free(placements: &[Placement], columns: u32) -> GridPosition {
    let occupied: HashSet<_> = placements.iter().map(|entry| slot(entry.position, columns)).collect();
    let mut index = 0;
    while occupied.contains(&index) { index += 1; }
    position_at(index, columns)
}

// Reserve every moving destination first. Only occupants of those cells are
// pushed forward, stopping at the first hole; unrelated cells stay untouched.
pub fn move_items(
    placements: &[Placement], selected: &HashSet<String>, anchor: &str,
    target: GridPosition, columns: u32,
) -> Vec<Placement> {
    let columns = columns.max(1);
    let moving: Vec<_> = placements.iter().filter(|entry| selected.contains(&entry.item_id)).collect();
    let Some(origin) = moving.iter().find(|entry| entry.item_id == anchor) else {
        return placements.to_vec();
    };
    let min_column = moving.iter().map(|entry| entry.position.column).min().unwrap_or(0) as i64;
    let max_column = moving.iter().map(|entry| entry.position.column).max().unwrap_or(0) as i64;
    let min_row = moving.iter().map(|entry| entry.position.row).min().unwrap_or(0) as i64;
    let max_row = moving.iter().map(|entry| entry.position.row).max().unwrap_or(0) as i64;
    let dx = (target.column as i64 - origin.position.column as i64)
        .clamp(-min_column, columns as i64 - 1 - max_column);
    let dy = (target.row as i64 - origin.position.row as i64)
        .clamp(-min_row, (MAX_GRID_ROW as i64 - max_row).max(0));
    let destinations: BTreeMap<usize, String> = moving.iter().map(|entry| {
        let position = GridPosition {
            column: (entry.position.column as i64 + dx) as u32,
            row: (entry.position.row as i64 + dy) as u32,
        };
        (slot(position, columns), entry.item_id.clone())
    }).collect();
    let occupied: BTreeMap<usize, String> = placements.iter()
        .filter(|entry| !selected.contains(&entry.item_id))
        .map(|entry| (slot(entry.position, columns), entry.item_id.clone())).collect();
    place_destinations(occupied, destinations, columns)
}

fn place_destinations(
    mut occupied: BTreeMap<usize, String>, destinations: BTreeMap<usize, String>, columns: u32,
) -> Vec<Placement> {
    let displaced: Vec<_> = destinations.keys().filter_map(|index| {
        occupied.remove(index).map(|id| (*index, id))
    }).collect();
    for (index, item_id) in displaced.into_iter().rev() {
        let mut next = index + 1;
        let mut pending = item_id;
        loop {
            while destinations.contains_key(&next) { next += 1; }
            match occupied.insert(next, pending) {
                Some(previous) => { pending = previous; next += 1; }
                None => break,
            }
        }
    }
    occupied.extend(destinations);
    occupied.into_iter().map(|(index, item_id)| Placement {
        item_id, position: position_at(index, columns),
    }).collect()
}

pub fn insert_items(
    library: &mut Library, category: &str, items: Vec<Item>, target: Option<GridPosition>, columns: u32,
) -> Vec<String> {
    let placements = arrange(&ordered_items(library, category), columns);
    let target = target.unwrap_or_else(|| first_free(&placements, columns));
    let start = slot(target, columns);
    let occupied = placements.iter().map(|entry| (slot(entry.position, columns), entry.item_id.clone())).collect();
    let ids: Vec<_> = items.iter().map(|item| item.id.clone()).collect();
    let destinations = ids.iter().enumerate().map(|(index, id)| (start + index, id.clone())).collect();
    library.item_order.extend(ids.iter().cloned());
    library.items.extend(items);
    save_positions(library, &place_destinations(occupied, destinations, columns));
    ids
}

// Fill target holes in source display order. Freeze both layouts before changing
// categories so legacy items in the source do not slide into the vacated cells.
pub fn transfer_items(
    library: &mut Library, source: &str, target: &str, selected: &HashSet<String>, columns: u32,
) -> Result<Vec<String>, String> {
    if !library.categories.iter().any(|category| category.id == source) {
        return Err("来源分组已不存在。".to_string());
    }
    if !library.categories.iter().any(|category| category.id == target) {
        return Err("接收项目的分组已不存在。".to_string());
    }
    if source == target || selected.is_empty() { return Ok(Vec::new()); }
    let columns = columns.max(1);
    let original = arrange(&ordered_items(library, source), columns);
    let moving: Vec<_> = original.iter().filter(|entry| selected.contains(&entry.item_id))
        .map(|entry| entry.item_id.clone()).collect();
    if moving.len() != selected.len() {
        return Err("部分项目已不在来源分组，请重新选择。".to_string());
    }
    let existing = arrange(&ordered_items(library, target), columns);
    let mut occupied: HashSet<_> = existing.iter()
        .map(|entry| (entry.position.row, entry.position.column)).collect();
    let mut positions: std::collections::HashMap<_, _> = original.into_iter().chain(existing)
        .map(|entry| (entry.item_id, entry.position)).collect();
    let mut next = 0;
    for id in &moving {
        let position = loop {
            let position = position_at(next, columns);
            next += 1;
            if occupied.insert((position.row, position.column)) { break position; }
        };
        positions.insert(id.clone(), position);
    }
    for item in &mut library.items {
        if let Some(position) = positions.get(&item.id) { item.grid_position = Some(*position); }
        if selected.contains(&item.id) { item.category = target.to_string(); }
    }
    Ok(moving)
}

pub fn save_positions(library: &mut Library, placements: &[Placement]) {
    let positions: std::collections::HashMap<_, _> = placements.iter()
        .map(|entry| (entry.item_id.as_str(), entry.position)).collect();
    for item in &mut library.items {
        if let Some(position) = positions.get(item.id.as_str()) {
            item.grid_position = Some(*position);
        }
    }
    // Keep itemOrder useful to older versions while preserving other groups.
    let mut ids = placements.iter().map(|entry| entry.item_id.clone());
    for id in &mut library.item_order {
        if positions.contains_key(id.as_str()) {
            if let Some(next) = ids.next() { *id = next; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(id: &str, index: usize) -> Placement {
        Placement { item_id: id.to_string(), position: position_at(index, 4) }
    }

    fn index_of(entries: &[Placement], id: &str) -> usize {
        slot(entries.iter().find(|entry| entry.item_id == id).unwrap().position, 4)
    }

    #[test]
    fn empty_destination_keeps_holes_and_other_icons() {
        let original = vec![placed("a", 0), placed("b", 1), placed("c", 9)];
        let selected = HashSet::from(["a".to_string()]);
        let moved = move_items(&original, &selected, "a", position_at(14, 4), 4);
        assert_eq!(index_of(&moved, "a"), 14);
        assert_eq!(index_of(&moved, "b"), 1);
        assert_eq!(index_of(&moved, "c"), 9);
        assert_eq!(first_free(&moved, 4), position_at(0, 4));
    }

    #[test]
    fn occupied_destination_pushes_chain_across_rows_until_a_hole() {
        let original = vec![placed("a", 0), placed("b", 3), placed("c", 4), placed("d", 8)];
        let moved = move_items(&original, &HashSet::from(["a".to_string()]), "a", position_at(3, 4), 4);
        assert_eq!(index_of(&moved, "a"), 3);
        assert_eq!(index_of(&moved, "b"), 4);
        assert_eq!(index_of(&moved, "c"), 5);
        assert_eq!(index_of(&moved, "d"), 8);
    }

    #[test]
    fn group_move_preserves_shape_and_reserves_all_destinations() {
        let original = vec![placed("a", 0), placed("b", 1), placed("c", 4),
            placed("d", 5), placed("e", 6)];
        let moved = move_items(&original, &HashSet::from(["a".to_string(), "b".to_string()]),
            "a", position_at(4, 4), 4);
        assert_eq!(index_of(&moved, "a"), 4);
        assert_eq!(index_of(&moved, "b"), 5);
        assert_eq!(index_of(&moved, "c"), 6);
        assert_eq!(index_of(&moved, "d"), 7);
        assert_eq!(index_of(&moved, "e"), 8);
        assert_eq!(moved.len(), original.len());
    }

    #[test]
    fn group_move_clamps_as_a_whole_at_top_and_right_edges() {
        let original = vec![placed("a", 5), placed("b", 6), placed("c", 9)];
        let selected = HashSet::from(["a".to_string(), "b".to_string(), "c".to_string()]);
        let moved = move_items(&original, &selected, "c", position_at(3, 4), 4);
        assert_eq!(index_of(&moved, "a"), 2);
        assert_eq!(index_of(&moved, "b"), 3);
        assert_eq!(index_of(&moved, "c"), 6);
    }

    #[test]
    fn legacy_items_fill_holes_without_taking_saved_positions() {
        let a = Item { id: "a".into(), ..Item::default() };
        let b = Item { id: "b".into(), grid_position: Some(position_at(0, 4)), ..Item::default() };
        let c = Item { id: "c".into(), grid_position: Some(position_at(9, 4)), ..Item::default() };
        let result = arrange(&[&a, &b, &c], 4);
        assert_eq!(index_of(&result, "a"), 1);
        assert_eq!(index_of(&result, "b"), 0);
        assert_eq!(index_of(&result, "c"), 9);
    }

    #[test]
    fn resized_and_malformed_positions_remain_unique_and_bounded() {
        let items: Vec<_> = (0..8).map(|i| Item { id: i.to_string(),
            grid_position: Some(GridPosition { column: u32::MAX, row: u32::MAX }),
            ..Item::default() }).collect();
        let refs: Vec<_> = items.iter().collect();
        for columns in [1, 3, 8] {
            let arranged = arrange(&refs, columns);
            let slots: HashSet<_> = arranged.iter().map(|entry| slot(entry.position, columns)).collect();
            assert_eq!(slots.len(), items.len());
            assert!(arranged.iter().all(|entry| entry.position.column < columns
                && entry.position.row <= MAX_GRID_ROW + items.len() as u32));
        }
    }

    #[test]
    fn positions_round_trip_and_other_groups_keep_their_order() {
        let mut library = Library::default();
        library.items = vec![Item { id: "a".into(), ..Item::default() },
            Item { id: "other".into(), category: "Work".into(), ..Item::default() },
            Item { id: "b".into(), ..Item::default() }];
        library.item_order = vec!["a".into(), "other".into(), "b".into()];
        save_positions(&mut library, &[placed("b", 3), placed("a", 17)]);
        assert_eq!(library.item_order, ["b", "other", "a"]);
        let restored: Library = serde_json::from_str(&serde_json::to_string(&library).unwrap()).unwrap();
        assert_eq!(arrange(&ordered_items(&restored, "General"), 4), vec![placed("b", 3), placed("a", 17)]);
        assert!(restored.items[1].grid_position.is_none());
    }

    #[test]
    fn batch_import_claims_the_drop_cells_and_keeps_original_files_as_paths() {
        let mut library = Library::default();
        library.items = vec![Item { id: "a".into(), grid_position: Some(position_at(3, 4)), ..Item::default() },
            Item { id: "b".into(), grid_position: Some(position_at(4, 4)), ..Item::default() }];
        library.normalize();
        let ids = insert_items(&mut library, "General", vec![
            Item { id: "file".into(), path: "C:\\桌面\\file.txt".into(), ..Item::default() },
            Item { id: "folder".into(), kind: "folder".into(), path: "C:\\桌面\\folder".into(), ..Item::default() },
        ], Some(position_at(3, 4)), 4);
        assert_eq!(ids, ["file", "folder"]);
        let arranged = arrange(&ordered_items(&library, "General"), 4);
        assert_eq!(index_of(&arranged, "file"), 3);
        assert_eq!(index_of(&arranged, "folder"), 4);
        assert_eq!(index_of(&arranged, "a"), 5);
        assert_eq!(index_of(&arranged, "b"), 6);
        assert_eq!(library.items[2].path, "C:\\桌面\\file.txt");
    }

    fn transfer_library() -> Library {
        let mut library = Library::default();
        library.categories.extend([crate::models::Category { id: "work".into(), ..Default::default() },
            crate::models::Category { id: "other".into(), ..Default::default() }]);
        for (id, category, index) in [("a", "General", Some(8)), ("b", "General", Some(1)),
            ("legacy", "General", None), ("saved", "work", Some(3)),
            ("target-legacy", "work", None), ("unrelated", "other", Some(2))] {
            let mut item = Item { id: id.into(), name: id.into(), category: category.into(),
                path: format!("C:\\资料\\{id}.lnk"), icon_url: Some("icons/custom.png".into()),
                grid_position: index.map(|index| position_at(index, 4)), ..Item::default() };
            item.extra.insert("future".into(), serde_json::json!({"id": id}));
            library.items.push(item);
            library.item_order.push(id.into());
        }
        library
    }

    #[test]
    fn transfer_fills_holes_in_display_order_and_preserves_data_after_reload() {
        let mut library = transfer_library();
        let before = library.clone();
        let selected = HashSet::from(["a".into(), "b".into()]);
        assert_eq!(transfer_items(&mut library, "General", "work", &selected, 4).unwrap(), ["b", "a"]);
        assert_eq!(library.item_order, before.item_order);
        for (id, category, index) in [("a", "work", 2), ("b", "work", 1), ("legacy", "General", 0),
            ("saved", "work", 3), ("target-legacy", "work", 0), ("unrelated", "other", 2)] {
            let item = library.items.iter().find(|item| item.id == id).unwrap();
            let mut expected = before.items.iter().find(|item| item.id == id).unwrap().clone();
            expected.category = category.into();
            expected.grid_position = Some(position_at(index, 4));
            assert_eq!(serde_json::to_value(item).unwrap(), serde_json::to_value(expected).unwrap());
        }
        let mut reloaded: Library = serde_json::from_value(serde_json::to_value(&library).unwrap()).unwrap();
        reloaded.normalize();
        assert_eq!(serde_json::to_value(reloaded).unwrap(), serde_json::to_value(library).unwrap());
    }

    #[test]
    fn single_transfer_to_empty_group_keeps_legacy_source_holes_and_accepts_general() {
        let mut library = transfer_library();
        library.categories.push(crate::models::Category { id: "empty".into(), ..Default::default() });
        library.items.push(Item { id: "legacy-2".into(), ..Item::default() });
        library.item_order.push("legacy-2".into());
        let selected = HashSet::from(["legacy".into()]);
        assert_eq!(transfer_items(&mut library, "General", "empty", &selected, 4).unwrap(), ["legacy"]);
        let source = arrange(&ordered_items(&library, "General"), 4);
        assert_eq!(source.iter().find(|entry| entry.item_id == "legacy-2").unwrap().position, position_at(2, 4));
        let moved = library.items.iter().find(|item| item.id == "legacy").unwrap();
        assert_eq!(moved.grid_position, Some(position_at(0, 4)));
        assert_eq!(transfer_items(&mut library, "empty", "General", &selected, 0).unwrap(), ["legacy"]);
        assert_eq!(library.items.iter().find(|item| item.id == "legacy").unwrap().category, "General");
    }

    #[test]
    fn invalid_and_same_group_transfers_leave_the_entire_library_unchanged() {
        let mut library = transfer_library();
        let before = serde_json::to_value(&library).unwrap();
        for (source, target, ids) in [("missing", "work", vec!["a"]),
            ("General", "missing", vec!["a"]), ("General", "work", vec!["a", "unrelated"]),
            ("General", "work", vec!["a", "missing"])] {
            let selected = ids.into_iter().map(String::from).collect();
            assert!(transfer_items(&mut library, source, target, &selected, 4).is_err());
            assert_eq!(serde_json::to_value(&library).unwrap(), before);
        }
        assert!(transfer_items(&mut library, "General", "General", &HashSet::from(["a".into()]), 4).unwrap().is_empty());
        assert!(transfer_items(&mut library, "General", "work", &HashSet::new(), 4).unwrap().is_empty());
        assert_eq!(serde_json::to_value(library).unwrap(), before);
    }

    #[test]
    fn all_small_multi_moves_keep_every_id_and_unique_positions() {
        let original: Vec<_> = (0..8).map(|index| placed(&index.to_string(), index)).collect();
        for mask in 1..256u32 {
            let selected: HashSet<_> = (0..8).filter(|index| mask & (1 << index) != 0)
                .map(|index| index.to_string()).collect();
            let anchor = original.iter().find(|entry| selected.contains(&entry.item_id)).unwrap();
            for target in 0..20 {
                let moved = move_items(&original, &selected, &anchor.item_id, position_at(target, 4), 4);
                assert_eq!(moved.len(), original.len());
                let ids: HashSet<_> = moved.iter().map(|entry| &entry.item_id).collect();
                let slots: HashSet<_> = moved.iter().map(|entry| slot(entry.position, 4)).collect();
                assert_eq!(ids.len(), original.len());
                assert_eq!(slots.len(), original.len());
            }
        }
    }
}
