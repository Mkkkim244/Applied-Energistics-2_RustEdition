use std::fs;
use std::path::PathBuf;

use mk_ae2_domain::acl::engine::Identifier;
use mk_ae2_domain::acl::knowledge::{KnowledgeBook, KnowledgeCategory, KnowledgeEntry, KnowledgePage};
use mk_ae2_domain::native_bridge::{
    GuideBookUiModel, GuideView, IncrementalTerminalDelta, TerminalEntryView, TerminalSortBy,
    TerminalSortDir, TerminalSubScreen, TerminalViewMode, VirtualTerminalState,
    format_compact_u128, resolve_screen_stylesheet,
};
use mk_ae2_domain::storage_cells::AeKey;

#[test]
fn resolve_all_54_upstream_screens_palette_and_inheritance() {
    let screens_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.cache/upstream/ae2/src/main/resources/assets/ae2/screens");
    assert!(
        screens_root.is_dir(),
        "expected upstream AE2 screens dir at {}",
        screens_root.display()
    );

    let mut rel_paths = Vec::new();
    fn collect_json(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
        for ent in fs::read_dir(dir).unwrap() {
            let p = ent.unwrap().path();
            if p.is_dir() {
                collect_json(&p, base, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("json") {
                out.push(
                    p.strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    collect_json(&screens_root, &screens_root, &mut rel_paths);
    rel_paths.sort();
    assert_eq!(rel_paths.len(), 54, "must verify all 54 upstream screen files");

    let loader = |rel: &str| -> Option<String> {
        fs::read_to_string(screens_root.join(rel)).ok()
    };

    for rel in &rel_paths {
        let resolved = resolve_screen_stylesheet(rel, &loader)
            .unwrap_or_else(|e| panic!("failed to resolve `{rel}`: {e}"));
        assert!(resolved.width >= 120 && resolved.height >= 120);
    }

    let crafting = resolve_screen_stylesheet("terminals/crafting_terminal.json", &loader).unwrap();
    assert_eq!(
        crafting.palette.get("DEFAULT_TEXT_COLOR").copied(),
        Some(0xFF_413F54)
    );
    assert!(crafting.terminal_style.is_some());
    assert!(crafting.slots.contains_key("CRAFTING_GRID"));
    assert_eq!(
        crafting.help_topic.as_deref(),
        Some("items-blocks-machines/terminals.md#crafting-terminal-ui")
    );

    let inscriber = resolve_screen_stylesheet("inscriber.json", &loader).unwrap();
    assert!(inscriber.background.is_some());
    assert!(inscriber.images.contains_key("progressBar"));
    assert!(inscriber.slots.contains_key("MACHINE_INPUT"));
}

#[test]
fn virtual_terminal_u128_compact_formatting_delta_search_and_craft_flow() {
    assert_eq!(format_compact_u128(0), "0");
    assert_eq!(format_compact_u128(999), "999");
    assert_eq!(format_compact_u128(1_500), "1.5K");
    assert_eq!(format_compact_u128(120_000), "120K");
    assert_eq!(format_compact_u128(2_500_000_000), "2.5G");
    assert_eq!(format_compact_u128(4_000_000_000_000_000), "4.0P");
    assert_eq!(format_compact_u128(3_000_000_000_000_000_000), "3.0E");

    let certus = AeKey::item("ae2:certus_quartz_crystal");
    let diamond = AeKey::item("minecraft:diamond");
    let cpu_storage = AeKey::item("ae2:crafting_storage_64k");

    let mut term = VirtualTerminalState::new("ae2:crafting_term");
    term.apply_delta(IncrementalTerminalDelta {
        full_sync: true,
        upserts: vec![
            TerminalEntryView {
                key: certus.clone(),
                stored_amount: 1_250_000,
                craftable: false,
                display_name: "Certus Quartz Crystal".into(),
            },
            TerminalEntryView {
                key: diamond.clone(),
                stored_amount: 42,
                craftable: false,
                display_name: "Diamond".into(),
            },
            TerminalEntryView {
                key: cpu_storage.clone(),
                stored_amount: 0,
                craftable: true,
                display_name: "64k Crafting Storage".into(),
            },
        ],
        removals: Vec::new(),
        active_cpu_jobs: 1,
    });
    assert_eq!(term.entries.len(), 3);

    // Filter `@ae2` + sort ascending by name
    term.search_query = "@ae2".into();
    term.sort_by = TerminalSortBy::Name;
    term.sort_dir = TerminalSortDir::Asc;
    let filtered = term.filtered_sorted_entries();
    assert_eq!(filtered.len(), 2);
    assert_eq!(filtered[0].display_name, "64k Crafting Storage");

    // Incremental update removes diamond
    term.apply_delta(IncrementalTerminalDelta {
        full_sync: false,
        upserts: Vec::new(),
        removals: vec![diamond],
        active_cpu_jobs: 2,
    });
    assert_eq!(term.entries.len(), 2);

    term.view_mode = TerminalViewMode::CraftableOnly;
    term.search_query.clear();
    assert_eq!(term.filtered_sorted_entries().len(), 1);

    // CraftAmount -> CraftConfirm -> CraftingCpuMonitor flow
    term.open_craft_amount(cpu_storage.clone());
    term.adjust_craft_amount(9);
    assert!(matches!(
        term.sub_screen,
        TerminalSubScreen::CraftAmount { amount: 10, .. }
    ));
    term.advance_to_confirm(4096, 0, 12);
    assert!(matches!(
        term.sub_screen,
        TerminalSubScreen::CraftConfirm {
            amount: 10,
            bytes_required: 4096,
            step_count: 12,
            ..
        }
    ));
    term.open_cpu_monitor();
    assert!(matches!(
        term.sub_screen,
        TerminalSubScreen::CraftingCpuMonitor { active_jobs: 2 }
    ));
    term.back_to_main();
    assert_eq!(term.sub_screen, TerminalSubScreen::Main);
}

#[test]
fn guidebook_model_help_topic_search_and_y_slicing() {
    let mut book = KnowledgeBook::new(
        Identifier::unchecked("ae2:guide"),
        "AE2 Guide",
        "Guide",
    );
    book.add_category(KnowledgeCategory {
        id: Identifier::unchecked("ae2:items_blocks_machines"),
        title: "Items & Machines".into(),
        description: "Machines".into(),
        icon: Identifier::unchecked("ae2:controller"),
        required_gate: None,
        sort_order: 1,
    });
    book.add_entry(KnowledgeEntry {
        id: Identifier::unchecked("ae2:items_blocks_machines/terminals"),
        category_id: Identifier::unchecked("ae2:items_blocks_machines"),
        title: "ME Terminals".into(),
        icon: Identifier::unchecked("ae2:terminal"),
        required_gate: None,
        sort_order: 1,
        pages: vec![
            KnowledgePage::Text {
                title: Some("ME Terminals".into()),
                body: "Browse stored items".into(),
            },
            KnowledgePage::Multiblock3D {
                structure_id: Identifier::unchecked("ae2:guide/controller_cluster"),
                caption: Some("3D Controller".into()),
            },
        ],
    });

    let mut ui = GuideBookUiModel::default();
    assert!(ui.open_help_topic(&book, "items-blocks-machines/terminals.md#crafting-terminal-ui"));
    assert!(matches!(
        &ui.view,
        GuideView::Entry { entry_id, .. } if entry_id == "ae2:items_blocks_machines/terminals"
    ));

    // Y-slice cycling: None -> min(0) -> 1 -> 2 -> None
    ui.step_slice_y(0, 2, 1);
    assert_eq!(ui.slice_y, Some(0));
    ui.step_slice_y(0, 2, 1);
    assert_eq!(ui.slice_y, Some(1));
    ui.step_slice_y(0, 2, 1);
    assert_eq!(ui.slice_y, Some(2));
    ui.step_slice_y(0, 2, 1);
    assert_eq!(ui.slice_y, None);

    ui.search_query = "Terminal".into();
    assert_eq!(ui.search_entries(&book).len(), 1);
    assert!(ui.go_back());
    assert_eq!(ui.view, GuideView::Index);
}
