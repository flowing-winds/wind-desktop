use std::collections::HashSet;

use crate::desktop;
use crate::models::{Category, Library};

pub const MAX_LABEL_LENGTH: usize = 20;
pub const ICON_CHOICES: [(&str, &str); 12] = [
    ("home", "主页"), ("layers", "分层"), ("globe", "网络"),
    ("folder", "文件"), ("briefcase", "工作"), ("code", "开发"),
    ("star", "收藏"), ("heart", "喜爱"), ("music", "音乐"),
    ("gamepad", "游戏"), ("book", "阅读"), ("tools", "工具"),
];

pub fn save_category(
    library: &mut Library, id: &str, label: &str, icon: &str, editing: bool,
) -> Result<(), String> {
    let label = label.trim();
    if label.is_empty() { return Err("请输入分组名称。".to_string()); }
    if label.chars().count() > MAX_LABEL_LENGTH {
        return Err(format!("分组名称最多 {} 个字。", MAX_LABEL_LENGTH));
    }
    if id.trim().is_empty() { return Err("分组 ID 无效。".to_string()); }
    if library.categories.iter().any(|category| category.id != id
        && category.label.trim().to_lowercase() == label.to_lowercase()) {
        return Err("已有同名分组，请换一个名称。".to_string());
    }
    if editing {
        let category = library.categories.iter_mut().find(|category| category.id == id)
            .ok_or_else(|| "该分组已不存在。".to_string())?;
        category.label = label.to_string();
        if !icon.trim().is_empty() { category.icon = icon.trim().to_string(); }
    } else {
        if library.categories.iter().any(|category| category.id == id) {
            return Err("分组 ID 已存在，请重新添加。".to_string());
        }
        library.categories.push(Category {
            id: id.to_string(), label: label.to_string(),
            icon: if icon.trim().is_empty() { "layers".to_string() } else { icon.trim().to_string() },
            ..Category::default()
        });
    }
    Ok(())
}

// Reserve existing target positions, then fill its holes in source display order.
// Keep every item, ID, resource reference, unknown field and global order entry.
pub fn delete_category(
    library: &mut Library, source: &str, target: &str, columns: u32,
) -> Result<usize, String> {
    if source == "General" { return Err("默认分组不能删除。".to_string()); }
    if source == target { return Err("请选择其他分组接收项目。".to_string()); }
    if !library.categories.iter().any(|category| category.id == source) {
        return Err("该分组已不存在。".to_string());
    }
    if !library.categories.iter().any(|category| category.id == target) {
        return Err("接收项目的分组已不存在。".to_string());
    }
    let columns = columns.max(1);
    let moving = desktop::arrange(&desktop::ordered_items(library, source), columns);
    if !moving.is_empty() {
        let existing = desktop::arrange(&desktop::ordered_items(library, target), columns);
        let mut occupied: HashSet<_> = existing.iter()
            .map(|entry| (entry.position.row, entry.position.column)).collect();
        for entry in &existing {
            if let Some(item) = library.items.iter_mut().find(|item| item.id == entry.item_id) {
                item.grid_position = Some(entry.position);
            }
        }
        let mut next = 0;
        for entry in &moving {
            let position = loop {
                let position = desktop::position_at(next, columns);
                next += 1;
                if occupied.insert((position.row, position.column)) { break position; }
            };
            if let Some(item) = library.items.iter_mut().find(|item| item.id == entry.item_id) {
                item.category = target.to_string();
                item.grid_position = Some(position);
            }
        }
    }
    library.categories.retain(|category| category.id != source);
    Ok(moving.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GridPosition, Item};
    use serde_json::json;

    fn library() -> Library {
        let mut library = Library::default();
        save_category(&mut library, "work", "工作", "briefcase", false).unwrap();
        save_category(&mut library, "other", "其他", "layers", false).unwrap();
        library
    }

    #[test]
    fn editing_preserves_identity_unknown_fields_and_general_customization_after_reload() {
        let mut library = library();
        library.categories[0].extra.insert("future".into(), json!({"enabled": true}));
        save_category(&mut library, "General", " 我的桌面 ", "star", true).unwrap();
        let mut reloaded: Library = serde_json::from_value(serde_json::to_value(&library).unwrap()).unwrap();
        reloaded.normalize();
        let general = &reloaded.categories[0];
        assert_eq!(general.id, "General");
        assert_eq!(general.label, "我的桌面");
        assert_eq!(general.icon, "star");
        assert!(!general.is_custom);
        assert_eq!(general.extra["future"]["enabled"], true);
    }

    #[test]
    fn invalid_edits_and_deletes_leave_the_library_unchanged() {
        let mut library = library();
        let before = serde_json::to_value(&library).unwrap();
        for (id, label, editing) in [("new", " ", false), ("new", "工作", false),
            ("work", "其他", true), ("missing", "有效名称", true), ("work", "新名称", false)] {
            assert!(save_category(&mut library, id, label, "star", editing).is_err());
        }
        assert!(save_category(&mut library, "new", &"字".repeat(21), "star", false).is_err());
        for (source, target) in [("General", "work"), ("work", "work"),
            ("missing", "General"), ("work", "missing")] {
            assert!(delete_category(&mut library, source, target, 4).is_err());
        }
        assert_eq!(serde_json::to_value(&library).unwrap(), before);
    }

    #[test]
    fn deletion_moves_all_items_without_overlapping_or_reordering_other_groups() {
        let mut library = library();
        for (id, category, position) in [("saved", "General", Some(3)),
            ("legacy", "General", None), ("b", "work", Some(8)),
            ("a", "work", Some(1)), ("unrelated", "other", Some(2))] {
            let mut item = Item { id: id.into(), name: id.into(), category: category.into(),
                path: format!("C:\\资料\\{id}.lnk"),
                grid_position: position.map(|index| desktop::position_at(index, 4)), ..Item::default() };
            item.extra.insert("future".into(), json!(id));
            library.item_order.push(id.into());
            library.items.push(item);
        }
        let original_order = library.item_order.clone();
        let unrelated = serde_json::to_value(&library.items[4]).unwrap();
        assert_eq!(delete_category(&mut library, "work", "General", 4).unwrap(), 2);
        assert_eq!(library.items.len(), 5);
        assert_eq!(library.item_order, original_order);
        assert_eq!(serde_json::to_value(&library.items[4]).unwrap(), unrelated);
        for (id, index) in [("saved", 3), ("legacy", 0), ("a", 1), ("b", 2)] {
            let item = library.items.iter().find(|item| item.id == id).unwrap();
            assert_eq!(item.category, "General");
            assert_eq!(item.grid_position, Some(desktop::position_at(index, 4)));
            assert_eq!(item.extra["future"], id);
            assert!(item.path.ends_with(&format!("{id}.lnk")));
        }
        let mut reloaded: Library = serde_json::from_value(serde_json::to_value(&library).unwrap()).unwrap();
        reloaded.normalize();
        assert_eq!(reloaded.categories.len(), 2);
        assert!(!reloaded.items.iter().any(|item| item.category == "work"));
    }

    #[test]
    fn deleting_empty_group_leaves_items_and_layout_untouched() {
        let mut library = library();
        library.items.push(Item { id: "a".into(), category: "General".into(),
            grid_position: Some(GridPosition { row: 12, column: 2 }), ..Item::default() });
        let before = serde_json::to_value(&library.items).unwrap();
        assert_eq!(delete_category(&mut library, "work", "other", 0).unwrap(), 0);
        assert_eq!(serde_json::to_value(&library.items).unwrap(), before);
    }
}
