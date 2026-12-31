use super::history::{clear_all_progress, clear_progress_for, restore_progress_entries, restore_removed, take_progress};
    use super::*;
    use serde_json::json;

    #[test]
    fn add_matches_normalized_titles_or_a_nonzero_media_id_on_the_same_tracker() {
        let mut s = Series::new("a".into(), "A".into(), json!({"url":"/one","title":"Moon: Rise!"}));
        let key = Series::title_key("MOON-rise");
        assert!(!s.matches_add("b", "/one", &key, &[]));
        s.in_library = true;
        assert!(s.matches_add("b", "/one", &key, &[]));
        assert!(!s.matches_add("a", "/one", &key, &[]));
        let track = |tracker, media_id| Track { tracker, media_id, ..Default::default() };
        s.tracks = vec![track(1, 42), track(2, 0)];
        assert!(s.matches_add("b", "/two", "other", &[track(1, 42)]));
        assert!(!s.matches_add("b", "/two", "other", &[track(2, 42), track(2, 0)]));
    }

    #[test]
    fn duplicate_marks_respect_languages_parts_fractions_and_manual_unread() {
        let mut s = Series::new("a".into(), "A".into(), json!({"url":"/one"}));
        let chapter = |url, group, n| json!({"url":url, "scanlator":group, "chapterNumber":n});
        s.chapters = Arc::new(vec![
            chapter("a", "[en] A", 2.5), chapter("b", "[en] B", 2.5), chapter("c", "[fr] C", 2.5),
            chapter("d", "[en] A", 2.), chapter("e", "[en] B", 2.), chapter("f", "[en] B", 2.),
            chapter("g", "[en] A", -1.), chapter("h", "[en] B", -1.),
        ]);
        s.mark_chapters(&["a".into()], true, false);
        assert_eq!(s.marks.len(), 1);
        s.mark_chapters(&["a".into(), "d".into(), "g".into()], true, true);
        assert_eq!(s.read_flags(&s.chapters), [true, true, false, true, false, false, true, false]);
        s.mark_chapters(&["a".into()], false, true);
        assert!(s.marks["b"]);
        assert!(!s.marks["a"]);
    }

    #[test]
    fn relative_times() {
        let now = 1_763_337_600_000;
        assert_eq!(ago(now - 30_000, now), "just now");
        assert_eq!(ago(now - 5 * 60_000, now), "5 min ago");
        assert_eq!(ago(now - 3 * 3_600_000, now), "3h ago");
        assert_eq!(ago(now - 30 * 3_600_000, now), "Yesterday");
        assert_eq!(ago(now - 4 * 86_400_000, now), "4 days ago");
        assert_eq!(ago(now - 9 * 86_400_000, now), "1 week ago");
        assert_eq!(ago(now - 40 * 86_400_000, now), "2025-10-08");
    }

    #[test]
    fn continue_reading_never_falls_back_to_an_older_chapter() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new((0..4).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        let all = s.chapters.to_vec();
        let some = vec![all[0].clone(), all[3].clone()]; // c3 and c0
        assert_eq!(s.resume_at(&all), Some((3, 0)));
        s.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "".into(), page: 5, pages: 9, at: 0 });
        assert_eq!(s.resume_at(&all), Some((2, 5)));
        assert_eq!(s.resume_at(&some), Some((0, 0)));
        assert_eq!(s.resume_at(&all[3..]), None);
        s.mark(&["/c3".into()], true);
        assert_eq!(s.resume_at(&some), None);
    }

    #[test]
    fn read_number_survives_unnumbered_and_hidden_chapters() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}"), "chapterNumber": -1.0 })).collect());
        s.mark(&["/c0".into(), "/c1".into()], true);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "".into(), page: 0, pages: 2, at: 0 });
        assert_eq!(s.read_number(), 2.);
        Arc::make_mut(&mut s.chapters)[3] = json!({ "url": "/c1", "chapterNumber": -1.0, "name": "Chapter 7" });
        assert_eq!(s.read_number(), 7.);
        s.marks.clear();
        s.progress = Some(Progress { chapter_url: "/gone".into(), chapter_name: "Ch. 9".into(), page: 1, pages: 2, at: 0 });
        assert_eq!(s.read_number(), 9.);
    }

    #[test]
    fn unread_counts_chapters_newer_than_the_latest_read() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.in_library = true;
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        assert_eq!(s.unread(), 0);
        s.mark(&["/c1".into()], true);
        s.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "".into(), page: 0, pages: 2, at: 0 });
        assert_eq!(s.unread(), 3); // c4, c3, c2
        assert_eq!(s.read_fraction(), Some(0.2));
        assert!(!s.caught_up());
        s.mark(&["/c0".into(), "/c2".into(), "/c3".into(), "/c4".into()], true);
        s.progress = Some(Progress { chapter_url: "/c4".into(), chapter_name: "".into(), page: 1, pages: 2, at: 0 });
        assert!(s.caught_up());
    }

    #[test]
    fn server_categories_take_over_their_numbers() {
        let mut store = Store::load(std::env::temp_dir().join("nano-no-such-library.json"));

        let cat = |id: i64, name: &str, order: i64, uid: i64| Category {
            id,
            name: name.into(),
            order,
            flags: 0,
            uid,
            version: 1,
            modified: 1,
        };

        store.data.categories = vec![
            cat(1, "Reading", 1, 11),
            cat(2, "Plan", 2, 22),
        ];

        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.categories = vec![2]; // Plan's internal ID
        store.data.series.push(Arc::new(s));

        // The phone has Reading at 2 and a new Done at 3.
        store.take_categories(
            vec![cat(0, "reading", 2, 33), cat(0, "Done", 3, 44)],
            Some(&[]),
        );

        let reading = store.data.categories.iter()
            .find(|c| c.name.eq_ignore_ascii_case("Reading"))
            .unwrap();

        assert_eq!(reading.order, 2);

        let plan = store.data.categories.iter()
            .find(|c| c.name.eq_ignore_ascii_case("Plan"))
            .unwrap();

        assert!(plan.order != 2 && plan.order != 3, "Plan moved out of the way");

        // Its ID stays the same, even though its order changed.
        assert_eq!(store.data.series[0].categories, [plan.id]);

        let done = store.data.categories.iter()
            .find(|c| c.name.eq_ignore_ascii_case("Done"))
            .unwrap();

        assert_eq!(done.order, 3);
        assert!(store.categories_changed(), "the move gets sent");
    }

    #[test]
    fn deleting_a_category_clears_its_nsfw_mark() {
        let mut store = Store::load(std::env::temp_dir().join("nano-no-such-library.json"));
        let cat = |name: &str, order: i64| Category {
            id: order + 1,
            name: name.into(),
            order,
            flags: 0,
            uid: order,
            version: 1,
            modified: 1,
        };
        store.data.categories = vec![cat("Reading", 1), cat("Spicy", 2)];
        store.data.prefs.nsfw_categories = vec![2];
        store.data.prefs.start_on = "2".into();
        store.drop_category(2);
        assert!(store.data.prefs.nsfw_categories.is_empty());
        assert!(store.data.prefs.start_on.is_empty());
        // The next category gets number 2 again and starts unmarked.
        let order = store
            .data
            .categories
            .iter()
            .map(|c| c.order)
            .max()
            .map_or(1, |o| o + 1);
        assert!(!store.data.prefs.nsfw_categories.contains(&order));
    }

    fn cat(id: i64, name: &str, order: i64, uid: i64, version: i64) -> Category {
        Category { id, name: name.into(), order, flags: 0, uid, version, modified: 1 }
    }

    fn two_categories() -> Store {
        let mut store = Store::load(std::env::temp_dir().join("nano-no-such-library.json"));
        store.data.categories = vec![cat(1, "Reading", 1, 11, 1), cat(2, "Done", 2, 22, 1)];
        store
    }

    #[test]
    fn a_deleted_category_waits_for_the_server_by_uid_and_stays_gone() {
        let mut store = two_categories();
        store.drop_category(2);
        assert_eq!(store.deleted_category_uids(), [22]);
        // Not sent yet
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1), cat(0, "Done", 2, 22, 1)], None);
        assert_eq!(store.data.categories.len(), 1, "not brought back");
        let sent = store.categories();
        store.categories_sent(&sent, &[22]);
        assert!(store.deleted_category_uids().is_empty());
        assert!(!store.categories_changed());
    }

    #[test]
    fn a_deletion_sent_while_another_was_made_keeps_the_new_one() {
        let mut store = two_categories();
        store.drop_category(2);
        let (sent, deleted) = (store.categories(), store.deleted_category_uids());
        store.drop_category(1);
        store.categories_sent(&sent, &deleted);
        assert_eq!(store.deleted_category_uids(), [11]);
        assert!(store.categories_changed(), "the second deletion still has to go");
    }

    #[test]
    fn a_category_made_again_takes_nothing_from_the_one_it_replaced() {
        let mut store = two_categories();
        store.drop_category(2);
        store.data.categories.push(cat(3, "Done", 2, 33, 1));
        // The server still has the old Done
        let mut old = cat(0, "Done", 2, 22, 9);
        old.flags = 5;
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1), old], None);
        let done = store.data.categories.iter().find(|c| c.name == "Done").unwrap();
        assert_eq!((done.uid, done.flags, done.version), (33, 0, 1));
    }

    #[test]
    fn a_category_deleted_on_the_phone_goes_from_here_and_from_its_series() {
        let mut store = two_categories();
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.categories = vec![1, 2];
        let mut meta = crate::sync::Meta::default();
        meta.sent.categories = vec![1, 2];
        meta.sent.category_orders = vec![1, 2];
        s.sync = Some(meta);
        store.data.series.push(Arc::new(s));
        store.data.prefs.nsfw_categories = vec![2];
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1)], None);
        assert_eq!(store.data.categories.len(), 1);
        let s = &store.data.series[0];
        assert_eq!(s.categories, [1]);
        let sent = &s.sync.as_ref().unwrap().sent;
        assert_eq!((sent.categories.clone(), sent.category_orders.clone()), (vec![1], vec![1]), "so the series isn't sent again for it");
        assert!(store.data.prefs.nsfw_categories.is_empty());
        assert!(!store.categories_changed());
    }

    #[test]
    fn only_what_a_merge_carried_can_be_dropped_by_its_answer() {
        let mut store = two_categories();
        let sent = store.categories();
        // Made while the merge was on its way
        store.data.categories.push(cat(3, "Plan", 3, 33, 1));
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1)], Some(&sent));
        let names: Vec<_> = store.categories().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Reading", "Plan"]);
    }

    #[test]
    fn a_snapshot_keeps_categories_that_have_not_been_sent_yet() {
        let mut store = two_categories();
        store.data.categories_changed = true;
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1)], None);
        assert_eq!(store.data.categories.len(), 2);
    }

    #[test]
    fn a_rename_on_the_phone_is_the_same_category() {
        let mut store = two_categories();
        store.take_categories(vec![cat(0, "Now reading", 1, 11, 2), cat(0, "Done", 2, 22, 1)], None);
        let names: Vec<_> = store.data.categories.iter().map(|c| (c.id, c.name.as_str(), c.uid)).collect();
        assert_eq!(names, [(1, "Now reading", 11), (2, "Done", 22)]);
        assert!(!store.categories_changed());
    }

    #[test]
    fn two_categories_swapped_on_the_phone_are_taken_without_sending_them_back() {
        let mut store = two_categories();
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.categories = vec![1];
        let mut meta = crate::sync::Meta::default();
        meta.sent.categories = vec![1];
        meta.sent.category_orders = vec![1];
        s.sync = Some(meta);
        store.data.series.push(Arc::new(s));
        store.take_categories(vec![cat(0, "Reading", 2, 11, 2), cat(0, "Done", 1, 22, 2)], None);
        let orders: Vec<_> = store.categories().into_iter().map(|c| (c.name, c.order, c.version)).collect();
        assert_eq!(orders, [("Done".to_string(), 1, 2), ("Reading".to_string(), 2, 2)]);
        assert!(!store.categories_changed(), "nothing here changed");
        assert_eq!(store.data.series[0].sync.as_ref().unwrap().sent.category_orders, [2], "the series is where the server has it");
    }

    #[test]
    fn a_category_only_here_that_clashes_moves_up() {
        let mut store = two_categories();
        store.data.categories.push(cat(3, "Plan", 3, 33, 1));
        // The phone put a new one at Plan's number
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1), cat(0, "Done", 2, 22, 1), cat(0, "Later", 3, 44, 1)], Some(&[]));
        let orders: Vec<_> = store.categories().into_iter().map(|c| (c.name, c.order)).collect();
        assert_eq!(orders, [("Reading".to_string(), 1), ("Done".to_string(), 2), ("Later".to_string(), 3), ("Plan".to_string(), 4)]);
        assert!(store.categories_changed(), "the move gets sent");
    }

    #[test]
    fn marks_determine_read_state_independently_of_progress() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        s.mark(&["/c1".into(), "/c0".into()], true);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "".into(), page: 0, pages: 4, at: 0 });
        assert_eq!(s.read_flags(&s.chapters), [false, false, false, true, true]); // c4 c3 c2 c1 c0
        assert_eq!(s.unread(), 3);
        s.mark(&["/c4".into(), "/c3".into()], true);
        s.mark(&["/c0".into()], false);
        assert_eq!(s.read_flags(&s.chapters), [true, true, false, true, false]);
        assert_eq!(s.new_flags(&s.chapters), [false, false, false, false, true]);
        assert_eq!(s.unread(), 1);
        assert!(!s.caught_up());
        s.mark(&["/c2".into(), "/c0".into()], true);
        assert!(s.caught_up());
        s.toggle_bookmark("/c3");
        assert!(s.bookmarks.contains("/c3"));
        s.toggle_bookmark("/c3");
        assert!(s.bookmarks.is_empty());
    }

    #[test]
    fn chapters_are_marked_independently() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.in_library = true;
        s.chapters = Arc::new((1..=10).rev().map(|i| json!({ "url": format!("/c{i}"), "chapterNumber": i as f64 })).collect());

        // Jumping to chapter 10 and finishing it marks only chapter 10 read.
        s.mark(&["/c10".into()], true);
        s.progress = Some(Progress { chapter_url: "/c10".into(), chapter_name: "Ch. 10".into(), page: 9, pages: 10, at: 100 });
        assert!(s.read_flags(&s.chapters)[0]);
        assert!(s.read_flags(&s.chapters)[1..].iter().all(|r| !*r));
        assert_eq!(s.unread(), 0);
        assert!(!s.caught_up());

        // Going back to chapter 5 and finishing it marks chapter 5 without clearing chapter 10.
        s.mark(&["/c5".into()], true);
        s.progress = Some(Progress { chapter_url: "/c5".into(), chapter_name: "Ch. 5".into(), page: 7, pages: 8, at: 200 });
        assert_eq!(s.marks.get("/c10"), Some(&true));
        assert_eq!(s.marks.get("/c5"), Some(&true));
        assert_eq!(s.marks.get("/c4"), None);
        assert_eq!(s.read_number(), 10.);
        assert_eq!(s.read_fraction(), Some(0.2));
    }

    #[test]
    fn legacy_progress_migrates_once_to_independent_marks() {
        let mut s: Series = serde_json::from_value(json!({
            "source": "1",
            "source_name": "S",
            "manga": { "url": "/m" },
            "in_library": true,
            "added_at": 0,
            "chapters": (0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect::<Vec<_>>(),
            "progress": { "chapter_url": "/c2", "chapter_name": "", "page": 1, "pages": 2, "at": 100 },
            "marks": { "/c0": false }
        }))
        .unwrap();
        assert!(!s.independent_chapters);
        s.migrate_read_marks();
        assert!(s.independent_chapters);
        assert_eq!(s.marks.get("/c2"), Some(&true));
        assert_eq!(s.marks.get("/c1"), Some(&true));
        assert_eq!(s.marks.get("/c0"), Some(&false));
        assert_eq!(s.marks.get("/c3"), None);
        assert_eq!(s.marks.get("/c4"), None);

        // Second call does not re-migrate if user later marks c1 unread.
        s.mark(&["/c1".into()], false);
        s.migrate_read_marks();
        assert_eq!(s.marks.get("/c1"), Some(&false));
    }

    #[test]
    fn gaps_in_the_main_group_are_filled_by_others() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let urls = |s: &Series| s.visible().iter().map(|c| c["url"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        assert!(s.visible().is_empty());
        // B starts at 3 and skips 5, and A's 1 was uploaded last
        s.chapters = Arc::new(vec![
            ch("/a1", "A", 1.), ch("/b7", "B", 7.), ch("/b6", "B", 6.), ch("/a5", "A", 5.), ch("/c5", "C", 5.), ch("/b4", "B", 4.), ch("/a4", "A", 4.), ch("/b3", "B", 3.), ch("/a2", "A", 2.), ch("/bx", "B", -1.),
        ]);
        assert_eq!(urls(&s), ["/b7", "/b6", "/a5", "/b4", "/b3", "/a2", "/a1", "/bx"]);

        // Reading a filled gap doesn't switch the main group
        s.mark(&["/a1".into(), "/a2".into(), "/b3".into(), "/b4".into(), "/bx".into()], true);
        s.progress = Some(Progress { chapter_url: "/a5".into(), chapter_name: "5".into(), page: 0, pages: 9, at: 1 });
        assert_eq!(urls(&s), ["/b7", "/b6", "/a5", "/b4", "/b3", "/a2", "/a1", "/bx"]);
        assert_eq!(s.stats().not_read, 3);
        s.mark(&["/a5".into(), "/b6".into(), "/b7".into()], true);
        assert!(s.stats().caught_up);

        // The release that was read is the one shown
        s.mark(&["/b4".into()], false);
        s.mark(&["/a4".into()], true);
        assert!(urls(&s).contains(&"/a4".to_string()) && !urls(&s).contains(&"/b4".to_string()));

        // A picked filter is left alone
        s.scanlators_chosen = true;
        s.hidden_scanlators = vec!["A".into(), "C".into()];
        assert_eq!(urls(&s), ["/b7", "/b6", "/b4", "/b3", "/bx"]);
    }

    #[test]
    fn gaps_are_not_filled_from_another_language() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/4", "[es-la] C", 4.), ch("/3", "[en] A", 3.), ch("/2", "[en] A", 2.), ch("/1", "[en] B", 1.)]);
        let urls: Vec<Value> = s.visible().iter().map(|c| c["url"].clone()).collect();
        assert_eq!(urls, ["/3", "/2", "/1"]);
    }

    #[test]
    fn a_number_only_a_hidden_group_has_stays_unread() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/b2", "B", 2.), ch("/a2", "A", 2.), ch("/a1", "A", 1.), ch("/b1", "B", 1.)]);
        s.hidden_scanlators = vec!["B".into()];
        s.scanlators_chosen = true;
        s.mark(&["/a1".into(), "/a2".into()], true);

        // Hidden releases of numbers already read add nothing
        assert!(s.stats().caught_up);
        assert_eq!(s.unread(), 0);

        // Chapter 3 is only out from the hidden group, twice over
        let mut list = vec![ch("/b3", "B", 3.), ch("/c3", "C", 3.)];
        list.extend(s.chapters.iter().cloned());
        s.chapters = Arc::new(list);
        s.hidden_scanlators.push("C".into());
        assert_eq!(s.stats(), Stats { unread: 1, not_read: 1, total_chapters: 3, caught_up: false, read_fraction: None });
        assert_eq!(s.unread(), 1);
        assert_eq!(s.visible().len(), 2);

        // Reading either release of it is enough
        s.mark(&["/c3".into()], true);
        assert!(s.stats().caught_up);
        assert_eq!(s.unread(), 0);
    }

    #[test]
    fn older_numbers_only_a_hidden_group_has_are_left_out() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/a3", "A", 3.), ch("/b2.5", "B", 2.5), ch("/b2", "B", 2.), ch("/a1", "A", 1.)]);
        s.hidden_scanlators = vec!["B".into()];
        s.scanlators_chosen = true;
        s.mark(&["/a1".into(), "/a3".into()], true);
        assert_eq!(s.stats(), Stats { unread: 0, not_read: 0, total_chapters: 2, caught_up: true, read_fraction: None });

        // A newer one still counts
        let mut list = vec![ch("/b4", "B", 4.)];
        list.extend(s.chapters.iter().cloned());
        s.chapters = Arc::new(list);
        assert_eq!(s.stats(), Stats { unread: 1, not_read: 1, total_chapters: 3, caught_up: false, read_fraction: None });
    }

    #[test]
    fn reading_one_groups_release_covers_the_others() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/b16", "B", 16.), ch("/a16", "A", 16.), ch("/b15", "B", 15.), ch("/a15", "A", 15.)]);
        s.scanlators_chosen = true;
        s.mark(&["/a15".into(), "/a16".into()], true);
        let done = Stats { unread: 0, not_read: 0, total_chapters: 2, caught_up: true, read_fraction: None };
        // Both shown, then only the one that wasn't read, then only the one that was
        for hidden in [vec![], vec!["A".to_string()], vec!["B".to_string()]] {
            s.hidden_scanlators = hidden;
            assert_eq!(s.stats(), done);
        }

        // A chapter nobody's release of was read counts once
        let mut list = vec![ch("/b17", "B", 17.), ch("/a17", "A", 17.)];
        list.extend(s.chapters.iter().cloned());
        s.chapters = Arc::new(list);
        s.hidden_scanlators.clear();
        assert_eq!(s.stats(), Stats { unread: 1, not_read: 1, total_chapters: 3, caught_up: false, read_fraction: None });

        // Two parts from one group share a number, and each needs reading
        s.hidden_scanlators.clear();
        s.chapters = Arc::new(vec![ch("/a16-2", "A", 16.), ch("/a16", "A", 16.)]);
        assert_eq!(s.stats().unread, 1);
        assert!(!s.stats().caught_up);
    }

    #[test]
    fn stats_of_matches_individual_methods() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        let assert_parity = |s: &Series| {
            let mut copy = s.clone();
            copy.chapters = Arc::new(s.counted());
            copy.hidden_scanlators.clear();
            copy.scanlators_chosen = true;
            assert_eq!(
                copy.stats_of(&copy.chapters),
                Stats {
                    unread: copy.unread(),
                    not_read: copy.read_flags(&copy.chapters).iter().filter(|r| !**r).count(),
                    total_chapters: copy.chapters.len(),
                    caught_up: copy.caught_up(),
                    read_fraction: copy.read_fraction(),
                }
            );
        };
        assert_parity(&s);
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        s.scanlators_chosen = true;
        assert_parity(&s);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "".into(), page: 0, pages: 4, at: 0 });
        assert_parity(&s);
        s.mark(&["/c4".into(), "/c3".into()], true);
        s.mark(&["/c0".into()], false);
        assert_parity(&s);
        s.mark(&["/c2".into(), "/c0".into()], true);
        assert_parity(&s);
        s.progress = Some(Progress { chapter_url: "/c4".into(), chapter_name: "".into(), page: 1, pages: 2, at: 0 });
        s.marks.clear();
        assert_parity(&s);
    }

    #[test]
    fn arc_vec_json_round_trip() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![json!({ "url": "/c1", "memo": { "k": "v" } })]);
        let encoded = serde_json::to_string(&s).unwrap();
        assert!(encoded.contains(r#""chapters":[{"#));
        let decoded: Series = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.chapters.as_ref(), s.chapters.as_ref());
    }

    #[test]
    fn deleting_a_timeline_entry_preserves_other_partial_chapters() {
        let mut s = Series::new("1".into(), "Test".into(), json!({"url":"/a"}));
        for chapter in ["earlier", "current"] {
            s.set_progress(Progress { chapter_url: chapter.into(), chapter_name: chapter.into(), page: 4, pages: 10, at: 100 });
        }
        let undo = take_progress(&mut s, 200, true).unwrap();
        assert!(s.kept() && s.progress.is_none());
        assert_eq!(s.resume_page("earlier"), 4);
        assert_eq!(s.resume_page("current"), 0);
        let mut series = vec![Arc::new(s)];
        restore_progress_entries(&mut series, vec![undo]);
        assert_eq!(series[0].resume_page("current"), 4);
    }

    #[test]
    fn clear_and_undo_history() {
        let mut lib = Series::new("1".into(), "S".into(), json!({ "url": "/a" }));
        lib.in_library = true;
        lib.progress = Some(Progress {
            chapter_url: "/c1".into(),
            chapter_name: "Ch.1".into(),
            page: 1,
            pages: 5,
            at: 100,
        });

        let mut transient = Series::new("1".into(), "S".into(), json!({ "url": "/b" }));
        transient.progress = Some(Progress {
            chapter_url: "/c2".into(),
            chapter_name: "Ch.2".into(),
            page: 2,
            pages: 5,
            at: 200,
        });

        let mut series = vec![Arc::new(lib), Arc::new(transient)];
        let single = clear_progress_for(&mut series, "1", "/b", 500).unwrap();
        assert!(matches!(single, HistoryEntry::Dropped(_)));
        series.retain(|s| s.kept());
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].url(), "/a");

        // Undo re-inserts a dropped non-library series.
        restore_progress_entries(&mut series, vec![single]);
        assert_eq!(series.len(), 2);
        assert_eq!(series[1].url(), "/b");
        assert_eq!(series[1].progress.as_ref().map(|p| p.at), Some(200));

        // Clear all produces Progress for library series and Dropped for transient ones.
        let snapshot = clear_all_progress(&mut series, 600);
        assert_eq!(snapshot.len(), 2);
        series.retain(|s| s.kept());
        assert_eq!(series.len(), 1);
        assert!(series[0].in_library);
        assert!(series[0].progress.is_none());
        assert_eq!(series[0].history_cleared_at, 600);

        // Reading /a again before Undo must not be overwritten by Undo.
        Arc::make_mut(&mut series[0]).progress = Some(Progress {
            chapter_url: "/c9".into(),
            chapter_name: "Ch.9".into(),
            page: 0,
            pages: 4,
            at: 700,
        });
        restore_progress_entries(&mut series, snapshot);
        assert_eq!(series.len(), 2, "dropped transient series is restored");
        assert_eq!(
            series[0].progress.as_ref().map(|p| p.chapter_url.as_str()),
            Some("/c9")
        );
        // Sequential individual removals accumulate and restore together.
        let e1 = clear_progress_for(&mut series, "1", "/a", 800).unwrap();
        let e2 = clear_progress_for(&mut series, "1", "/b", 810).unwrap();
        series.retain(|s| s.kept());
        assert_eq!(series.len(), 1);
        assert!(series[0].progress.is_none());
        restore_progress_entries(&mut series, vec![e1, e2]);
        assert_eq!(series.len(), 2);
        assert_eq!(
            series[0].progress.as_ref().map(|p| p.chapter_url.as_str()),
            Some("/c9")
        );
        assert_eq!(
            series[1].progress.as_ref().map(|p| p.chapter_url.as_str()),
            Some("/c2")
        );
    }

    #[test]
    fn chapter_progress_is_per_chapter() {
        let p = ChapterProgress { page: 11, pages: 30 };
        assert!(p.partial());
        assert!(!ChapterProgress { page: 29, pages: 30 }.partial());

        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.set_progress(Progress { chapter_url: "/c1".into(), chapter_name: "Ch. 1".into(), page: 11, pages: 30, at: 100 });
        assert_eq!(s.resume_page("/c1"), 11);
        s.mark(&["/c1".into()], false);
        assert!(s.chapter_progress.is_empty());
        assert_eq!(s.resume_page("/c1"), 0);

        s.set_progress(Progress { chapter_url: "/c2".into(), chapter_name: "Ch. 2".into(), page: 5, pages: 20, at: 200 });
        let mut list = vec![Arc::new(s)];
        clear_all_progress(&mut list, 300);
        assert!(list[0].chapter_progress.is_empty());
    }


#[cfg(test)]
#[test]
fn prefs_read_from_old_files() {
    let d: Data =
        serde_json::from_str(r#"{"series":[],"vertical_reader":true,"host_heap_mb":128}"#).unwrap();
    assert!(d.prefs.vertical_reader && !d.prefs.auto_download);
    assert_eq!(d.prefs.host_heap_mb, Some(128));
    assert!(
        serde_json::to_string(&d)
            .unwrap()
            .contains(r#""vertical_reader":true"#)
    );
}

#[cfg(test)]
#[test]
fn the_old_json_library_moves_into_sqlite_once() {
    let dir = std::env::temp_dir().join(format!("nano-move-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json = dir.join("library.json");
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m", "title": "T" }));
    s.in_library = true;
    s.chapters = Arc::new(vec![serde_json::json!({ "url": "/c1" })]);
    let data = Data { series: vec![Arc::new(s)], ..Default::default() };
    std::fs::write(&json, serde_json::to_vec(&data).unwrap()).unwrap();

    let store = Store::load(json.clone());
    assert_eq!(store.all_series().len(), 1);
    assert!(dir.join("library.db").exists());
    assert!(!json.exists() && dir.join("library.json.pre-sqlite").exists());

    let again = Store::load(json);
    assert_eq!(again.all_series()[0].chapters.len(), 1);
    assert!(again.all_series()[0].in_library);
}

#[cfg(test)]
#[test]
#[ignore]
fn sqlite_matches_json_on_a_real_library() {
    use std::time::Instant;
    let src: PathBuf = std::env::var_os("NANO_BENCH_FILE").expect("set NANO_BENCH_FILE").into();
    let dir = std::env::temp_dir().join(format!("nano-real-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json = dir.join("library.json");
    std::fs::copy(&src, &json).unwrap();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;

    let t = Instant::now();
    let mut expected: Data = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    for s in &mut expected.series {
        Arc::make_mut(s).migrate_read_marks();
    }
    println!("BENCH json_load_ms {:.1}", ms(t));
    let want = serde_json::to_value(&expected.series).unwrap();

    let t = Instant::now();
    let first = Store::load(json.clone());
    println!("BENCH migrate_ms {:.1}", ms(t));
    assert_eq!(serde_json::to_value(first.all_series()).unwrap(), want, "migrated library differs");
    drop(first);

    let t = Instant::now();
    let second = Store::load(json.clone());
    println!("BENCH sqlite_load_ms {:.1}", ms(t));
    assert_eq!(serde_json::to_value(second.all_series()).unwrap(), want, "reloaded library differs");
    drop(second);

    let json_bytes = std::fs::metadata(dir.join("library.json.pre-sqlite")).unwrap().len();
    let db_bytes = std::fs::metadata(dir.join("library.db")).unwrap().len();
    println!("BENCH json_bytes {json_bytes} db_bytes {db_bytes}");

    // Reading on in one series, saved the old way and the new way.
    let mut db = db::Db::new(dir.join("library.db"));
    let mut data = db.load().unwrap().unwrap();
    let p = data.series.iter().position(|s| s.progress.is_some()).unwrap_or(0);
    Arc::make_mut(&mut data.series[p]).progress = Some(Progress { chapter_url: "/x".into(), chapter_name: "x".into(), page: 7, pages: 9, at: 1 });
    let t = Instant::now();
    let rows = db.save(data.clone()).unwrap();
    println!("BENCH sqlite_one_change_save_ms {:.2} rows {rows}", ms(t));
    let t = Instant::now();
    let rows = db.save(data.clone()).unwrap();
    println!("BENCH sqlite_no_change_save_ms {:.2} rows {rows}", ms(t));
    let t = Instant::now();
    std::fs::write(dir.join("old.json"), serde_json::to_vec(&data).unwrap()).unwrap();
    println!("BENCH json_save_ms {:.2}", ms(t));
}

#[cfg(test)]
fn migrated(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("nano-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json = dir.join("library.json");
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m", "title": "T" }));
    s.in_library = true;
    s.chapters = Arc::new(vec![serde_json::json!({ "url": "/c1" })]);
    std::fs::write(&json, serde_json::to_vec(&Data { series: vec![Arc::new(s)], ..Default::default() }).unwrap()).unwrap();
    drop(Store::load(json.clone()));
    (dir, json)
}

#[cfg(test)]
fn wreck(dir: &Path) {
    std::fs::write(dir.join("library.db"), vec![0xAB; 4096]).unwrap();
    let _ = std::fs::remove_file(dir.join("library.db-wal"));
    let _ = std::fs::remove_file(dir.join("library.db-shm"));
}

#[cfg(test)]
#[test]
fn a_broken_database_comes_back_from_the_last_backup() {
    let (dir, json) = migrated("from-backup");
    assert!(dir.join("library.db.bak").exists(), "the first launch keeps a backup");
    // Something done after the upgrade, then another backup, then the database breaks.
    let mut db = db::Db::new(dir.join("library.db"));
    let mut data = db.load().unwrap().unwrap();
    Arc::make_mut(&mut data.series[0]).added_at = 42;
    db.save(data).unwrap();
    drop(db);
    db::backup(&dir.join("library.db"), &dir.join("library.db.bak")).unwrap();
    wreck(&dir);

    let store = Store::load(json);
    assert_eq!(store.all_series().len(), 1);
    assert_eq!(store.all_series()[0].added_at, 42, "newer than the copy kept at the upgrade");
    assert!(dir.join("library.db.broken").exists());
}

#[cfg(test)]
#[test]
fn backup_keeps_previous_file_on_failure_and_auto_backup_is_atomic() {
    let dir = std::env::temp_dir().join(format!("nano-bak-atomic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("library.db.bak");
    std::fs::write(&dest, b"GOOD_PREV_BACKUP").unwrap();
    // Missing or corrupt source must fail without creating an empty DB, deleting the existing backup, or leaving .bak.new.
    let missing_src = dir.join("missing.db");
    assert!(db::backup(&missing_src, &dest).is_err());
    assert!(!missing_src.exists());
    assert_eq!(std::fs::read(&dest).unwrap(), b"GOOD_PREV_BACKUP");
    assert!(!dest.with_extension("bak.new").exists());
    let corrupt_src = dir.join("corrupt.db");
    std::fs::write(&corrupt_src, vec![0xABu8; 4096]).unwrap();
    assert!(db::backup(&corrupt_src, &dest).is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), b"GOOD_PREV_BACKUP");
    assert!(!dest.with_extension("bak.new").exists());

    let auto_dir = dir.join("auto");
    let written = Store::write_auto_backup(b"AUTO".to_vec(), auto_dir.clone(), 3).unwrap();
    assert_eq!(std::fs::read(&written).unwrap(), b"AUTO");
    assert!(!written.with_extension("tachibk.tmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn restore_backup_ignores_stale_wal_file() {
    let (dir, _json) = migrated("stale-wal");
    let db_path = dir.join("library.db");
    let bak = dir.join("library.db.bak");
    assert!(bak.exists());
    // Leave stale corrupt -wal/-shm directly beside db_path and call restore_backup directly.
    std::fs::write(&db_path, vec![0xAB; 4096]).unwrap();
    std::fs::write(format!("{}-wal", db_path.display()), vec![0xFF; 4096]).unwrap();
    std::fs::write(format!("{}-shm", db_path.display()), vec![0xEE; 4096]).unwrap();
    let mut db = db::Db::new(db_path.clone());
    let data = Store::restore_backup(&db_path, &mut db).expect("restore_backup must succeed after removing stale WAL/SHM");
    assert_eq!(data.series.len(), 1);
    assert!(data.series[0].in_library);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn kept_preserves_tracked_and_merged_non_library_series() {
    let mut tracked = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/tracked" }));
    assert!(!tracked.kept());
    tracked.tracks.push(Track { tracker: 1, media_id: 42, ..Default::default() });
    assert!(tracked.kept(), "non-library series with tracker link must stay kept");

    let dir = std::env::temp_dir().join(format!("nano-kept-merged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::load(dir.join("library.json"));
    store.edit_prefs_direct(|p| {
        p.library_options.merged_sources.insert(
            LibraryOptions::series_key("1", "/primary"),
            vec![MergedSource { source: "2".into(), source_name: "S2".into(), url: "/secondary".into(), title: "Sec".into(), was_in_library: false }],
        );
    });
    let sec = Series::new("2".into(), "S2".into(), serde_json::json!({ "url": "/secondary" }));
    assert!(!sec.kept());
    store.apply_series_edit(|list| list.push(Arc::new(sec)));
    assert!(store.get("2", "/secondary").is_some(), "merged secondary must not be dropped by apply_series_edit");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn without_a_backup_it_falls_back_to_the_copy_kept_at_the_upgrade() {
    let (dir, json) = migrated("from-snapshot");
    std::fs::remove_file(dir.join("library.db.bak")).unwrap();
    wreck(&dir);

    let store = Store::load(json.clone());
    assert_eq!(store.all_series().len(), 1);
    assert!(store.all_series()[0].in_library);
    assert!(dir.join("library.db.broken").exists());
    assert!(dir.join("library.json.pre-sqlite").exists(), "the snapshot stays for next time");
    assert!(!json.exists());
    drop(store);
    assert_eq!(Store::load(json).all_series().len(), 1, "the rebuilt database loads");
}

#[cfg(test)]
#[test]
fn with_nothing_left_it_starts_empty_instead_of_failing() {
    let (dir, json) = migrated("nothing-left");
    std::fs::remove_file(dir.join("library.db.bak")).unwrap();
    std::fs::remove_file(dir.join("library.json.pre-sqlite")).unwrap();
    wreck(&dir);
    assert!(Store::load(json).all_series().is_empty());
}

#[cfg(test)]
#[test]
fn a_library_from_a_newer_nano_is_spotted_and_left_alone() {
    let (dir, json) = migrated("too-new");
    assert!(!Store::too_new(&json));
    let db = dir.join("library.db");
    rusqlite::Connection::open(&db).unwrap().pragma_update(None, "user_version", 999).unwrap();
    let before = std::fs::read(&db).unwrap();
    assert!(Store::too_new(&json));
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert!(!dir.join("library.db.broken").exists());
    wreck(&dir);
    assert!(!Store::too_new(&json), "a broken one still goes to recovery");
    assert!(!Store::too_new(&dir.join("none.json")));
}

#[cfg(test)]
#[test]
fn undoing_a_removal_brings_the_series_back_and_resends_it() {
    let mut old = Series::new("1".into(), "A".into(), serde_json::json!({ "url": "/a" }));
    old.in_library = true;
    old.added_at = 42;
    let mut meta = crate::sync::Meta::default();
    meta.sent.in_library = true;
    old.sync = Some(meta);
    let mut kept = vec![old.clone()];
    kept[0].in_library = false;
    let mut kept_arc: Vec<Arc<Series>> = kept.into_iter().map(Arc::new).collect();
    restore_removed(&mut kept_arc, vec![old.clone()]);
    let kept: Vec<Series> = kept_arc.into_iter().map(|a| (*a).clone()).collect();
    assert!(kept.len() == 1 && kept[0].in_library && kept[0].added_at == 42);
    let mut dropped = vec![];
    restore_removed(&mut dropped, vec![old]);
    assert!(dropped[0].in_library && crate::sync::unsent(&dropped[0]));
}

#[cfg(test)]
#[test]
fn old_json_category_orders_are_migrated_to_ids() {
    use crate::sync::{Meta, Snapshot};

    let mut series = Series::new(
        "1".into(),
        "S".into(),
        serde_json::json!({ "url": "/m" }),
    );

    series.categories = vec![0, 2, 99];

    series.sync = Some(Meta {
        sent: Snapshot {
            categories: vec![0, 2, 99],
            ..Default::default()
        },
    });

    series.sync1 = Some(Meta {
        sent: Snapshot {
            categories: vec![0, 2, 99],
            ..Default::default()
        },
    });

    let data = Data {
        series: vec![Arc::new(series)],
        categories: vec![
            Category {
                id: 0,
                name: "Reading".into(),
                order: 0,
                flags: 0,
                uid: 0,
                version: 1,
                modified: 1,
            },
            Category {
                id: 0,
                name: "Plan to Read".into(),
                order: 2,
                flags: 0,
                uid: 2,
                version: 1,
                modified: 1,
            },
        ],
        prefs: Prefs {
            nsfw_categories: vec![2, 99],
            ..Default::default()
        },
        ..Default::default()
    };

    let mut json = serde_json::to_value(&data).unwrap();

    // Simulate an older library.json where Category.id did not exist.
    for category in json["categories"].as_array_mut().unwrap() {
        category.as_object_mut().unwrap().remove("id");
    }

    let mut migrated: Data = serde_json::from_value(json).unwrap();

    Store::migrate_legacy_category_ids(&mut migrated);

    assert_eq!(migrated.categories[0].id, 1);
    assert_eq!(migrated.categories[1].id, 3);

    assert_eq!(migrated.series[0].categories, vec![1, 3]);

    assert_eq!(
        migrated.series[0].sync.as_ref().unwrap().sent.categories,
        vec![1, 3]
    );

    assert_eq!(
        migrated.series[0].sync1.as_ref().unwrap().sent.categories,
        vec![1, 3]
    );

    assert_eq!(migrated.prefs.nsfw_categories, vec![3]);
    assert_eq!(
        migrated.series[0].sync.as_ref().unwrap().sent.category_orders,
        vec![0, 2]
    );

    assert_eq!(
        migrated.series[0].sync1.as_ref().unwrap().sent.category_orders,
        vec![0, 2]
    );
}

#[cfg(test)]
#[test]
fn merging_duplicates_carries_reads_bookmarks_categories_tracks_and_newer_progress() {
    let ch = |url: &str, n: f64| serde_json::json!({ "url": url, "name": format!("Ch. {n}"), "chapterNumber": n });
    let mut keep = Series::new("a".into(), "Src A".into(), serde_json::json!({ "url": "/a", "title": "Test" }));
    keep.in_library = true;
    keep.added_at = 200;
    keep.categories = vec![1];
    keep.chapters = Arc::new(vec![ch("/a/1", 1.), ch("/a/2", 2.), ch("/a/3", 3.)]);
    keep.set_progress(Progress { chapter_url: "/a/1".into(), chapter_name: "Ch. 1".into(), page: 2, pages: 10, at: 10 });
    keep.tracks.push(Track { tracker: 1, media_id: 10, ..Track::default() });

    let mut donor = Series::new("b".into(), "Src B".into(), serde_json::json!({ "url": "/b", "title": "Test!" }));
    donor.in_library = true;
    donor.added_at = 100;
    donor.categories = vec![1, 2];
    donor.chapters = Arc::new(vec![ch("/b/1", 1.), ch("/b/2", 2.), ch("/b/3", 3.)]);
    donor.mark(&["/b/1".into(), "/b/2".into()], true);
    donor.marks.insert("/b/3".into(), false);
    donor.chapter_progress.insert("/b/3".into(), ChapterProgress { page: 4, pages: 12 });
    donor.reader = Some(ReaderPrefs { mode: "vertical".into(), page_gap: Some(8), ..ReaderPrefs::default() });
    donor.toggle_bookmark("/b/3");
    donor.set_progress(Progress { chapter_url: "/b/2".into(), chapter_name: "Ch. 2".into(), page: 5, pages: 15, at: 50 });
    donor.tracks.push(Track { tracker: 1, media_id: 99, ..Track::default() });
    donor.tracks.push(Track { tracker: 2, media_id: 20, ..Track::default() });

    Store::merge_series_into(&mut keep, vec![donor]);

    assert_eq!(keep.added_at, 100);
    assert_eq!(keep.categories, vec![1, 2]);
    assert_eq!(keep.marks.get("/a/1"), Some(&true));
    assert_eq!(keep.marks.get("/a/2"), Some(&true));
    assert_eq!(keep.marks.get("/a/3"), Some(&false));
    assert_eq!(keep.chapter_progress.get("/a/3").map(|c| (c.page, c.pages)), Some((4, 12)));
    assert_eq!(keep.reader.as_ref().map(|r| (r.mode.as_str(), r.page_gap)), Some(("vertical", Some(8))));
    assert!(keep.bookmarks.contains("/a/3"));
    assert_eq!(keep.progress.as_ref().unwrap().chapter_url, "/a/2");
    assert_eq!(keep.progress.as_ref().unwrap().page, 5);
    assert_eq!(keep.tracks.len(), 2);
    assert_eq!(keep.tracks.iter().find(|t| t.tracker == 1).unwrap().media_id, 10);

    let mut ov = SeriesOverride { title: "KeepTitle".into(), notes: "keep note".into(), ..SeriesOverride::default() };
    let d_ov = SeriesOverride { title: "DonorTitle".into(), artist: "DonorArtist".into(), status: Some(2), notes: "donor note".into(), ..SeriesOverride::default() };
    assert!(merge_series_override_into(&mut ov, &d_ov));
    assert_eq!(ov.title, "KeepTitle");
    assert_eq!(ov.artist, "DonorArtist");
    assert_eq!(ov.status, Some(2));
    assert_eq!(ov.notes, "keep note\n\ndonor note");
}

#[cfg(test)]
#[test]
fn resume_at_falls_back_to_first_unread_when_unstarted_or_missing() {
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m" }));
    s.chapters = Arc::new((0..3).rev().map(|i| serde_json::json!({ "url": format!("/c{i}") })).collect());
    let all = s.chapters.to_vec();
    s.mark(&["/c0".into()], true);
    assert_eq!(s.resume_at(&all), Some((1, 0)), "unstarted skips read chapter /c0 and picks /c1");
    s.progress = Some(Progress { chapter_url: "/removed".into(), chapter_name: "".into(), page: 2, pages: 5, at: 1 });
    assert_eq!(s.resume_at(&all), Some((1, 0)), "missing progress url falls back to first unread");
    s.mark(&["/c1".into(), "/c2".into()], true);
    s.progress = None;
    assert_eq!(s.resume_at(&all), None, "all read returns None");
}

#[cfg(test)]
#[test]
fn category_uids_are_unique_nonzero_and_forget_cleans_prefs() {
    let dir = std::env::temp_dir().join(format!("kuro-catuid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    let mut seen = std::collections::HashSet::new();
    for i in 0..32 {
        let uid = store.new_category_uid();
        assert!(uid > 0, "category uid must be positive and non-zero");
        assert!(seen.insert(uid), "category uids must not collide");
        store.data.categories.push(Category { id: i + 1, name: format!("C{i}"), order: i, flags: 0, uid, version: 1, modified: 0 });
    }
    store.data.prefs.auto_delete_excluded_cats = vec![1, 2];
    store.data.prefs.library_options.categories.insert(1, CategoryView::default());
    store.data.prefs.library_options.categories.insert(2, CategoryView::default());
    store.forget_category(1, false);
    assert_eq!(store.data.prefs.auto_delete_excluded_cats, vec![2]);
    assert!(!store.data.prefs.library_options.categories.contains_key(&1));
    assert!(store.data.prefs.library_options.categories.contains_key(&2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn best_duplicate_prefers_tracked_downloaded_and_more_chapters() {
    let ch = |u: &str| serde_json::json!({ "url": u, "name": u });
    let mut s1 = Series::new("a".into(), "A".into(), serde_json::json!({ "url": "/1", "title": "X" }));
    s1.chapters = Arc::new(vec![ch("/1")]);
    let mut s2 = Series::new("b".into(), "B".into(), serde_json::json!({ "url": "/2", "title": "X" }));
    s2.chapters = Arc::new(vec![ch("/1"), ch("/2"), ch("/3")]);
    assert_eq!(Store::best_duplicate_index(&[s1.clone(), s2.clone()], &|_| true, &[0, 0]), 1);
    assert_eq!(Store::best_duplicate_index(&[s1.clone(), s2.clone()], &|_| true, &[2, 0]), 0);
    s2.tracks.push(Track { tracker: 1, media_id: 42, ..Track::default() });
    assert_eq!(Store::best_duplicate_index(&[s1, s2], &|_| true, &[5, 0]), 1);
}

#[cfg(test)]
#[test]
fn is_visible_combines_nsfw_and_hidden_categories_consistently() {
    let dir = std::env::temp_dir().join(format!("kuro-vis-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    store.data.prefs.hidden_categories = vec![10];
    store.data.prefs.nsfw_categories = vec![20];
    store.data.prefs.nsfw_sources = vec!["nsfw-src".into()];
    store.data.prefs.nsfw.library = true;
    store.data.prefs.nsfw.history = true;
    store.data.prefs.nsfw.downloaded = true;
    store.data.prefs.nsfw.updates = false;

    let mk = |src: &str, url: &str, cats: Vec<i64>, in_lib: bool| {
        let mut s = Series::new(src.into(), src.into(), serde_json::json!({ "url": url, "title": url }));
        s.categories = cats;
        s.in_library = in_lib;
        s
    };

    let uncat = mk("safe", "/uncat", vec![], true);
    let visible = mk("safe", "/vis", vec![1], true);
    let hidden_only = mk("safe", "/hid", vec![10], true);
    let dual = mk("safe", "/dual", vec![1, 10], true);
    let nsfw_cat = mk("safe", "/ncat", vec![20], true);
    let nsfw_src = mk("nsfw-src", "/nsrc", vec![1], true);
    let not_in_lib = mk("safe", "/out", vec![1], false);

    assert!(store.is_visible(Area::Library, &uncat, false));
    assert!(store.is_visible(Area::Library, &visible, false));
    assert!(!store.is_visible(Area::Library, &hidden_only, false));
    assert!(store.is_visible(Area::Library, &hidden_only, true));
    assert!(store.is_visible(Area::Library, &dual, false));
    assert!(!store.is_visible(Area::Library, &nsfw_cat, false));
    assert!(!store.is_visible(Area::Library, &nsfw_cat, true));
    assert!(!store.is_visible(Area::Library, &nsfw_src, true));
    // Updates NSFW toggle is off, so NSFW source/category are visible there when hidden cats unlocked.
    assert!(store.is_visible(Area::Updates, &nsfw_cat, false));
    assert!(store.is_visible(Area::Updates, &nsfw_src, false));
    assert!(!store.is_visible(Area::Updates, &hidden_only, false));

    store.data.series = vec![uncat, visible, hidden_only, dual, nsfw_cat, nsfw_src, not_in_lib].into_iter().map(Arc::new).collect();
    store.invalidate_indices();
    assert!(store.in_visible_library(Area::Library, "safe", "/vis"));
    assert!(store.in_visible_library(Area::Library, "safe", "/dual"));
    assert!(!store.in_visible_library(Area::Library, "safe", "/hid"));
    assert!(!store.in_visible_library(Area::Library, "safe", "/ncat"));
    assert!(!store.in_visible_library(Area::Library, "nsfw-src", "/nsrc"));
    assert!(!store.in_visible_library(Area::Library, "safe", "/out"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn redacted_for_diag_strips_secrets_hosts_paths_recents_and_ids() {
    let mut p = Prefs {
        webdav_pass: "secret_pw_91".into(),
        ..Prefs::default()
    };
    p.gdrive_token = "secret_gt_92".into();
    p.self_hosted_key = "secret_sk_93".into();
    p.cbz_password = "secret_cp_94".into();
    p.mangadex_refresh_token = "secret_mr_95".into();
    p.privacy_pin_hash = "secret_ph_96".into();
    p.webdav_url = "https://private.dav".into();
    p.webdav_user = "alice_user".into();
    p.self_hosted_url = "https://komga.local".into();
    p.self_hosted_user = "bob_user".into();
    p.doh_url = "https://dns.private/query".into();
    p.proxy_url = "http://user:proxy_pw_97@proxy.private:8080".into();
    p.data_saver_proxy = "https://proxy.private/".into();
    p.download_dir = r"C:\Users\Alice\Downloads".into();
    p.auto_backup_dir = r"C:\Users\Alice\Backups".into();
    p.local_dir = r"C:\Users\Alice\Manga".into();
    p.discord_client_id = "123456789".into();
    p.trusted_extensions = vec!["eu.kanade.test".into()];
    p.library_options.recent_sources = vec!["src1_recent".into()];
    p.library_options.recent_global_searches = vec!["secret query".into()];
    p.library_options.merged_sources.insert("s1\u{1}/secret-url".into(), vec![]);
    p.library_options.presets.push(LibraryPreset {
        id: 1,
        name: "secret_preset_name".into(),
        query: "secret_preset_query".into(),
        ..Default::default()
    });
    p.hidden_categories = vec![42];
    p.nsfw_categories = vec![77];
    p.nsfw_sources = vec!["nsfw_src_88".into()];
    p.mixed_sources = vec!["mixed_src_99".into()];
    let j = serde_json::to_string(&p.redacted_for_diag()).unwrap();
    for needle in [
        "secret_pw_91", "secret_gt_92", "secret_sk_93", "secret_cp_94", "secret_mr_95", "secret_ph_96",
        "private.dav", "alice_user", "komga.local", "bob_user",
        "dns.private", "proxy_pw_97", "proxy.private", "Alice", "123456789", "eu.kanade.test", "src1_recent", "secret query",
        "secret-url", "secret_preset_name", "secret_preset_query", "42", "77", "nsfw_src_88", "mixed_src_99",
    ] {
        assert!(!j.contains(needle), "leaked `{needle}` in redacted prefs:\n{j}");
    }
}

#[cfg(test)]
#[test]
fn spawn_bg_drains_and_store_flush_persists_dirty_state() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    spawn_bg("test-drain", move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        flag.store(true, Ordering::SeqCst);
    });
    drain_bg();
    assert!(done.load(Ordering::SeqCst));

    let dir = std::env::temp_dir().join(format!("kuro-flush-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json_path = dir.join("library.json");
    let mut store = Store::load(json_path.clone());
    store.data.prefs.theme = "yomi".into();
    store.dirty = true;
    store.meta_dirty = true;
    store.flush();
    // Second call must stay idempotent after shutdown(), and closed actor must refuse late saves.
    store.flush();
    assert!(store.db.save_sync(actor::SaveJob::Full(store.data.clone())).is_err());
    drop(store);

    let reloaded = Store::load(json_path);
    assert_eq!(reloaded.prefs().theme, "yomi");
    drop(reloaded);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn db_actor_serializes_events_sessions_and_serves_ro_reads() {
    let dir = std::env::temp_dir().join(format!("kuro-actor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("library.db");
    let mut db = db::Db::new(db_path.clone());
    let mut data = Data::default();
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/a", "title": "A" }));
    s.chapters = Arc::new(vec![serde_json::json!({ "url": "/a/c1", "name": "Ch.1" })]);
    data.series.push(Arc::new(s));
    db.save(data).unwrap();

    let actor = actor::DbActor::spawn(db);
    // Fire-and-forget FIFO writes followed immediately by snapshot+clear must observe ALL queued writes!
    actor.record_read_event("1".into(), "/a".into(), "/a/c1".into(), "Ch.1".into(), 1, 10, 1_763_337_600_000);
    actor.record_read_event("1".into(), "/a".into(), "/a/c2".into(), "Ch.2".into(), 2, 10, 1_763_337_601_000);
    actor.record_session("2026-12-26".into(), "1\u{1}/a".into(), 30, 5, 1);
    actor.record_session("2026-12-26".into(), "1\u{1}/a".into(), 45, 7, 0);

    let cleared = actor.snapshot_and_clear_read_events().unwrap();
    assert_eq!(cleared.len(), 2, "FIFO order guarantees both queued events landed before clear");
    assert!(actor.read_events_ro(10).is_empty());

    actor.restore_read_events(cleared).unwrap();
    let ro_events = actor.read_events_ro(10);
    assert_eq!(ro_events.len(), 2);

    let ro_sessions = actor.session_stats_ro();
    assert_eq!(ro_sessions.len(), 1);
    assert_eq!((ro_sessions[0].seconds, ro_sessions[0].pages, ro_sessions[0].chapters), (75, 12, 1));

    let ro_chapters = actor.chapters_of_ro("1\u{1}/a").unwrap();
    assert_eq!(ro_chapters.len(), 1);
    assert_eq!(ro_chapters[0]["url"], "/a/c1");

    // Shut down twice to verify idempotency and closed-channel errors.
    actor.shutdown();
    actor.shutdown();
    assert!(actor.save_sync(actor::SaveJob::Full(Data::default())).is_err());
    assert!(actor.set_override("1\u{1}/a".into(), SeriesOverride::default()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_sync_account_purges_stale_pb_and_v1_cache() {
    let dir = std::env::temp_dir().join(format!("kuroyomi-sync-purge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sync_dir = dir.join("sync");
    let v1_dir = sync_dir.join("v1");
    std::fs::create_dir_all(&v1_dir).unwrap();
    let v2_pb = sync_dir.join("abcdef0123456789.pb");
    let v1_pb = v1_dir.join("1234567890abcdef.pb");
    let v1_bin = sync_dir.join("v1-before-upload.bin");
    let keep_txt = sync_dir.join("keep.txt");
    for p in [&v2_pb, &v1_pb, &v1_bin, &keep_txt] {
        std::fs::write(p, b"old-account").unwrap();
    }

    let mut store = Store::load(dir.join("library.json"));
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/a", "title": "A" }));
    s.in_library = true;
    s.sync = Some(crate::sync::Meta::default());
    s.sync1 = Some(crate::sync::Meta::default());
    store.apply_series_edit(|list| list.push(Arc::new(s)));
    store.data.sync.host = "https://old.example".into();
    store.data.sync.key = "old-key".into();
    store.data.sync.cursor = 42;
    store.data.sync.v1_etag = "\"etag-old\"".into();

    // Same account is a no-op and leaves cache intact.
    assert!(!store.apply_sync_account("https://old.example/", " old-key "));
    assert!(v2_pb.exists() && v1_pb.exists() && v1_bin.exists());

    // Changing account resets cursor/etag/sync snapshots, bumps sync_gen, and purges stale .pb + v1 snapshot files.
    let gen_before = store.sync_gen();
    assert!(store.apply_sync_account("https://new.example/", "new-key"));
    assert_eq!(store.sync_gen(), gen_before.wrapping_add(1));
    assert_eq!(store.sync_config().host, "https://new.example");
    assert_eq!(store.sync_config().key, "new-key");
    assert_eq!(store.sync_config().cursor, 0);
    assert!(store.sync_config().v1_etag.is_empty());
    assert!(store.all_series()[0].sync.is_none());
    assert!(store.all_series()[0].sync1.is_none());
    assert!(!v2_pb.exists(), "sync/*.pb must be removed on account change");
    assert!(!v1_pb.exists(), "sync/v1/*.pb must be removed on account change");
    assert!(!v1_bin.exists(), "v1-before-upload.bin must be removed on account change");
    assert!(keep_txt.exists(), "unrelated files should stay untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn seed_chapter_progress_fills_missing_entry_even_when_non_empty() {
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/a", "title": "A" }));
    s.chapter_progress.insert("/c1".into(), ChapterProgress { page: 2, pages: 10 });
    s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "Ch 2".into(), page: 5, pages: 20, at: 100 });
    s.seed_chapter_progress();
    assert_eq!(s.chapter_progress.get("/c1").map(|p| (p.page, p.pages)), Some((2, 10)));
    assert_eq!(s.chapter_progress.get("/c2").map(|p| (p.page, p.pages)), Some((5, 20)));
}

#[test]
fn load_leaves_healthy_db_untouched_on_non_corrupt_error() {
    let dir = std::env::temp_dir().join(format!("kuroyomi-noncorrupt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("library.db");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE t(x INT); PRAGMA user_version = 99;").unwrap();
    }
    let _store = Store::load(dir.join("library.json"));
    assert!(db_path.is_file(), "healthy non-corrupt db must NOT be renamed to .broken");
    let broken_exists = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().contains("broken"));
    assert!(!broken_exists, "must not create .broken file for non-corrupt open error");
    drop(_store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn category_undo_restores_memberships_prefs_and_clears_tombstone() {
    let mut store = Store::load(std::env::temp_dir().join("kuroyomi-cat-undo-no-such-library.json"));
    let mut s = Series::new("src".into(), "Src".into(), serde_json::json!({ "url": "/s1", "title": "One" }));
    s.in_library = true;
    s.categories = vec![7];
    let cat = Category { id: 7, name: "Favorites".into(), order: 0, flags: 0, uid: 999_001, version: 2, modified: 123 };
    store.test_setup(vec![cat], vec![s], |p| {
        p.default_category = Some(7);
        p.hidden_categories = vec![7];
        p.nsfw_categories = vec![7];
        p.auto_delete_excluded_cats = vec![7];
        p.start_on = "7".into();
        p.library_options.categories.insert(7, CategoryView { sort: "title".into(), ..Default::default() });
    });

    let undo = store.snapshot_and_drop_category(7).expect("should snapshot category 7");
    assert!(store.categories().is_empty());
    assert!(store.library()[0].categories.is_empty());
    assert_eq!(store.deleted_category_uids(), vec![999_001]);
    assert_eq!(store.prefs().default_category, None);
    assert!(store.prefs().hidden_categories.is_empty());
    assert!(store.prefs().nsfw_categories.is_empty());
    assert!(store.prefs().auto_delete_excluded_cats.is_empty());
    assert_eq!(store.prefs().start_on, "");

    assert!(store.apply_restore_category(undo));
    assert_eq!(store.categories().len(), 1);
    assert_eq!(store.categories()[0].id, 7);
    assert_eq!(store.categories()[0].uid, 999_001);
    assert_eq!(store.library()[0].categories, vec![7]);
    assert!(store.deleted_category_uids().is_empty());
    assert_eq!(store.prefs().default_category, Some(7));
    assert_eq!(store.prefs().hidden_categories, vec![7]);
    assert_eq!(store.prefs().nsfw_categories, vec![7]);
    assert_eq!(store.prefs().auto_delete_excluded_cats, vec![7]);
    assert_eq!(store.prefs().start_on, "7");
    assert_eq!(store.prefs().library_options.categories.get(&7).map(|v| v.sort.as_str()), Some("title"));
}

#[test]
fn secondary_indices_and_matching_add_stay_in_sync() {
    let dir = std::env::temp_dir().join(format!("kuro-idx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::load(dir.join("library.json"));

    let mut a = Series::new("srcA".into(), "SrcA".into(), json!({ "url": "/a", "title": "Solo Leveling" }));
    a.in_library = true;
    a.categories = vec![1, 2];
    a.tracks.push(Track { tracker: 2, media_id: 9001, ..Default::default() });

    let mut b = Series::new("srcB".into(), "SrcB".into(), json!({ "url": "/b", "title": "Other Name" }));
    b.in_library = true;
    b.categories = vec![2];
    b.tracks.push(Track { tracker: 2, media_id: 9001, ..Default::default() });

    let mut transient = Series::new("srcA".into(), "SrcA".into(), json!({ "url": "/t", "title": "Solo Leveling" }));
    transient.in_library = false;

    store.test_setup(vec![], vec![a, b, transient], |_| {});
    store.overrides.insert(
        ("srcB".into(), "/b".into()),
        SeriesOverride { title: "Solo Leveling".into(), ..Default::default() },
    );
    store.invalidate_indices();

    assert!(store.in_library("srcA", "/a"));
    assert!(!store.in_library("srcA", "/t"));
    assert_eq!(store.get("srcA", "/a").unwrap().title(), "Solo Leveling");
    assert_eq!(store.by_category(1).len(), 1);
    assert_eq!(store.by_category(2).len(), 2);
    assert_eq!(store.by_source("srcA").len(), 2);
    assert_eq!(store.by_source("srcB").len(), 1);
    assert_eq!(store.by_title_key("sololeveling").len(), 3, "indexes raw and override title keys");
    assert_eq!(store.by_track(2, 9001).len(), 2);

    // matching_add deduplicates hits matching both title_key and track, skipping self and non-library rows.
    let hits = store.matching_add(
        "srcA",
        "/a",
        "sololeveling",
        &[Track { tracker: 2, media_id: 9001, ..Default::default() }],
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source, "srcB");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn view_model_and_override_cover_cache_avoid_render_stat() {
    let dir = std::env::temp_dir().join(format!("kuro-vm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cover_file = dir.join("custom.png");
    std::fs::write(&cover_file, b"png").unwrap();

    let mut store = Store::load(dir.join("library.json"));
    let mut s = Series::new("src".into(), "Src".into(), json!({
        "url": "/m",
        "title": "Raw Title",
        "status": 1,
        "author": "Raw Author",
        "genre": ["Action", "Drama"],
        "thumbnailUrl": "https://img/raw.jpg"
    }));
    s.in_library = true;
    store.test_setup(vec![], vec![s], |p| p.update_skip_completed = true);
    assert!(store.should_update_series(store.get("src", "/m").unwrap()));

    let ov = SeriesOverride {
        title: "Custom Title".into(),
        status: Some(2),
        author: "Custom Author".into(),
        cover_path: cover_file.to_string_lossy().into_owned(),
        notes: "Pinned note".into(),
        ..Default::default()
    };
    store.update_override_cover_cache(&("src".into(), "/m".into()), &ov.cover_path);
    store.overrides.insert(("src".into(), "/m".into()), ov);
    store.invalidate_indices();
    store.bump_overrides_gen();

    let vm = store.view_model("src", "/m").unwrap();
    assert_eq!(vm.raw_title, "Raw Title");
    assert_eq!(vm.display_title, "Custom Title");
    assert_eq!(vm.status, Some(2));
    assert_eq!(vm.author, "Custom Author");
    assert_eq!(vm.notes, "Pinned note");
    assert_eq!(vm.override_cover.as_deref(), Some(cover_file.as_path()));
    assert!(!store.should_update_series(store.get("src", "/m").unwrap()), "override Completed skips updates");

    // Removing the file does NOT invalidate cached existence until refresh_override_covers runs.
    std::fs::remove_file(&cover_file).unwrap();
    assert_eq!(store.override_cover("src", "/m").as_deref(), Some(cover_file.as_path()));
    let ov_before = store.overrides_gen();
    store.refresh_override_covers();
    assert_eq!(store.override_cover("src", "/m"), None);
    assert_eq!(store.overrides_gen(), ov_before.wrapping_add(1));

    for md in [false, true] {
        let out = store.format_library_export(md);
        assert!(out.contains("Custom Title"));
        assert!(!out.contains("Raw Title"));
        assert!(out.contains("Completed"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn granular_revision_channels_isolate_changes() {
    let dir = std::env::temp_dir().join(format!("kuro-gens-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::load(dir.join("library.json"));
    let (p0, l0, h0, pr0, o0, d0) = (
        store.prefs_gen(),
        store.library_gen(),
        store.history_gen(),
        store.progress_gen(),
        store.overrides_gen(),
        store.downloads_gen(),
    );
    store.record_session("src", "/m", 10, 2, 0);
    assert_eq!(store.history_gen(), h0.wrapping_add(1));
    assert_eq!(
        (store.prefs_gen(), store.library_gen(), store.progress_gen(), store.overrides_gen(), store.downloads_gen()),
        (p0, l0, pr0, o0, d0)
    );
    crate::downloads::bump_disk_gen();
    assert!(store.downloads_gen() != d0);
    let mut store = store;
    let d1 = store.downloads_gen();
    store.bump_downloads_gen();
    assert_eq!(store.downloads_gen(), d1.wrapping_add(1));
    store.bump_prefs_gen();
    assert_eq!(store.prefs_gen(), p0.wrapping_add(1));
    assert_eq!((store.library_gen(), store.progress_gen(), store.overrides_gen()), (l0, pr0, o0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duplicate_source_url_suffix_keys_load_distinct_chapters_and_backups() {
    let dir = std::env::temp_dir().join(format!("kuro-dupkeys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json_path = dir.join("library.json");
    let db_path = json_path.with_extension("db");

    let mut s1 = Series::new("src".into(), "Src".into(), json!({ "url": "/dup", "title": "First" }));
    s1.chapters = Arc::new(vec![json!({ "url": "/c1", "name": "Ch. 1" })]);
    s1.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "Ch. 1".into(), page: 0, pages: 5, at: 100 });
    let mut s2 = Series::new("src".into(), "Src".into(), json!({ "url": "/dup", "title": "Second" }));
    s2.chapters = Arc::new(vec![json!({ "url": "/c2", "name": "Ch. 2" })]);
    s2.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "Ch. 2".into(), page: 0, pages: 5, at: 200 });

    let mut db = db::Db::new(db_path);
    db.save(Data { series: vec![Arc::new(s1), Arc::new(s2)], ..Default::default() }).unwrap();
    db.checkpoint_and_close();
    drop(db);

    let mut store = Store::load(json_path);
    assert_eq!(store.all_series().len(), 2);
    assert!(!store.all_series()[0].chapters_loaded && !store.all_series()[1].chapters_loaded);
    assert_eq!(store.db_key_at(0), "src\u{1}/dup");
    assert_eq!(store.db_key_at(1), "src\u{1}/dup\u{1}2");

    // RO chapters_of uses pointer identity + suffix keys.
    assert_eq!(store.chapters_of(&store.all_series()[0])[0]["url"], "/c1");
    assert_eq!(store.chapters_of(&store.all_series()[1])[0]["url"], "/c2");

    // Backup snapshots load distinct chapter lists per duplicate row.
    let (json_bytes, count) = store.backup_json().unwrap();
    assert_eq!(count, 2);
    let doc: serde_json::Value = serde_json::from_slice(&json_bytes).unwrap();
    assert_eq!(doc["series"][0]["chapters"][0]["url"], "/c1");
    assert_eq!(doc["series"][1]["chapters"][0]["url"], "/c2");

    // ensure_chapters loads both duplicate rows with their own distinct chapters.
    store.ensure_chapters("src", "/dup");
    assert_eq!(store.all_series()[0].chapters[0]["url"], "/c1");
    assert_eq!(store.all_series()[1].chapters[0]["url"], "/c2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn backup_snapshots_load_distinct_chapters_when_first_duplicate_filtered_or_loaded() {
    let dir = std::env::temp_dir().join(format!("kuro-dupbak-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json_path = dir.join("library.json");
    let db_path = json_path.with_extension("db");

    // Row 0 has NO backup data; Row 1 is lazy and has progress.
    let mut s0 = Series::new("src".into(), "Src".into(), json!({ "url": "/dup", "title": "Row0" }));
    s0.chapters = Arc::new(vec![json!({ "url": "/c0", "name": "Ch. 0" })]);
    let mut s1 = Series::new("src".into(), "Src".into(), json!({ "url": "/dup", "title": "Row1" }));
    s1.chapters = Arc::new(vec![json!({ "url": "/c1", "name": "Ch. 1" })]);
    s1.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "Ch. 1".into(), page: 0, pages: 5, at: 200 });

    let mut db = db::Db::new(db_path);
    db.save(Data { series: vec![Arc::new(s0), Arc::new(s1)], ..Default::default() }).unwrap();
    db.checkpoint_and_close();
    drop(db);

    let store = Store::load(json_path);
    let (json_bytes, count) = store.backup_json().unwrap();
    assert_eq!(count, 1);
    let doc: serde_json::Value = serde_json::from_slice(&json_bytes).unwrap();
    assert_eq!(doc["series"][0]["chapters"][0]["url"], "/c1", "filtered Row 0 must not shift Row 1's DB key");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prefs_downloads_and_pauses_work() {
    let mut p = Prefs::default();
    let mut s = Series::new("s1".into(), "S1".into(), json!({ "url": "/m" }));
    s.categories = vec![3];
    assert!(!p.downloads(&s));
    p.auto_download = true;
    assert!(p.downloads(&s));
    p.auto_by_category = true;
    assert!(!p.downloads(&s), "no auto category selected yet");
    p.auto_categories = vec![3];
    assert!(p.downloads(&s));
    s.auto_download = Some(false);
    assert!(!p.downloads(&s), "Never wins");
    s.auto_download = None;
    s.categories.clear();
    assert!(!p.downloads(&s));
    p.auto_categories.push(NO_CATEGORY);
    assert!(p.downloads(&s));
    p.auto_download = false;
    assert!(!p.downloads(&s));
    s.auto_download = Some(true);
    assert!(p.downloads(&s), "Always wins");

    p.paused_sources = vec!["s1".into()];
    assert!(p.pauses(&s));
    p.paused_sources.clear();
    s.categories = vec![7];
    p.paused_categories = vec![7];
    assert!(p.pauses(&s));
}

#[test]
fn with_found_id_updates_memo_only_when_changed() {
    let saved = json!({ "url": "/m", "title": "Saved", "memo": { "id": "wrong" } });
    let found = |memo: Value| json!({ "url": "/m", "title": "Found", "memo": memo });
    let fixed = with_found_id(&saved, &found(json!({ "id": "right" }))).unwrap();
    assert_eq!(fixed, json!({ "url": "/m", "title": "Saved", "memo": { "id": "right" } }));
    assert!(with_found_id(&fixed, &found(json!({ "id": "right" }))).is_none());
    assert!(with_found_id(&saved, &found(json!({}))).is_none());
    assert!(with_found_id(&json!({ "url": "/m" }), &found(json!({ "id": "right" }))).is_some());
}

#[test]
fn follow_rename_merges_and_remaps_chapter_state() {
    let listed = |title: &str, count: i64| -> Vec<Value> {
        (1..=count)
            .rev()
            .flat_map(|n| {
                [n * 10 + 1, n * 10].map(|id| {
                    json!({
                        "url": format!("title/x1-{title}/{id}-chapter-{n}"),
                        "chapterNumber": n as f64,
                        "scanlator": "Asura",
                        "dateUpload": n * 1_000_000
                    })
                })
            })
            .collect()
    };
    let make = |title: &str| {
        let mut s = Series::new("1".into(), "Comix".into(), json!({ "url": format!("/x1-{title}"), "title": title }));
        s.chapters = Arc::new(listed(title, 5));
        s
    };
    let (mut old, mut new_s) = (make("old"), make("new"));
    old.in_library = true;
    old.mark(&["title/x1-old/20-chapter-2".into()], true);
    old.bookmarks.insert("title/x1-old/31-chapter-3".into());
    old.progress = Some(Progress { chapter_url: "title/x1-old/40-chapter-4".into(), chapter_name: "".into(), page: 2, pages: 9, at: 10 });
    new_s.mark(&["title/x1-new/50-chapter-5".into()], true);
    new_s.progress = Some(Progress { chapter_url: "title/x1-new/50-chapter-5".into(), chapter_name: "".into(), page: 8, pages: 9, at: 20 });
    new_s.auto_download = Some(false);
    let mut series = vec![Arc::new(old), Arc::new(new_s)];
    assert!(follow_rename_slice(&mut series, "1", "/x1-old", Some("/x1-new"), &listed("new", 6)));
    series.retain(|s| s.kept());
    assert_eq!(series.len(), 1);
    let s = &series[0];
    assert_eq!((s.url(), s.site_url(), s.in_library), ("/x1-old", Some("/x1-new"), true));
    assert_eq!(s.auto_download, Some(false));
    assert!(s.marks.contains_key("title/x1-new/20-chapter-2"));
    assert!(s.marks.contains_key("title/x1-new/50-chapter-5"));
    assert!(s.bookmarks.contains("title/x1-new/31-chapter-3"));
    assert_eq!(s.progress.as_ref().map(|p| p.chapter_url.as_str()), Some("title/x1-new/50-chapter-5"));
    assert_eq!(find_series_arc(&series, "1", "/x1-new"), Some(0));
    assert!(!follow_rename_slice(&mut series, "1", "/x1-old", Some("/x1-new"), &listed("new", 6)), "unchanged rename must not dirty series");
    assert!(follow_rename_slice(&mut series, "1", "/x1-old", None, &listed("old", 6)), "clearing stale siteUrl must report change");
    assert!(!follow_rename_slice(&mut series, "1", "/x1-old", None, &listed("old", 6)), "second clear is a no-op");
    assert_eq!(find_series_arc(&series, "1", "/x1-new"), None);
}

#[test]
fn follow_rename_clears_unsynced_ghost_and_skips_merged_keys() {
    let chs = |tag: &str| -> Vec<Value> {
        (1..=4)
            .map(|n| {
                json!({
                    "url": format!("t/{tag}/{n}"),
                    "chapterNumber": n as f64,
                    "scanlator": "G",
                    "dateUpload": n * 1_000_000
                })
            })
            .collect()
    };
    let mut old = Series::new("1".into(), "S".into(), json!({ "url": "/old", "title": "Old" }));
    old.in_library = true;
    old.chapters = Arc::new(chs("old"));
    // Secondary merged key sharing tail "1" must not remap onto primary chapter "t/new/1".
    old.marks.insert(format!("{MERGED_KEY_PREFIX}2\u{1}t/sec/1"), true);

    let mut dup = Series::new("1".into(), "S".into(), json!({ "url": "/new", "title": "New" }));
    dup.chapters = Arc::new(chs("new"));
    dup.progress = Some(Progress { chapter_url: "t/new/2".into(), chapter_name: "".into(), page: 3, pages: 10, at: 50 });
    dup.tracks.push(Track { tracker: 1, media_id: 99, ..Default::default() });
    dup.chapter_progress.insert("t/new/2".into(), ChapterProgress { page: 3, pages: 10 });
    dup.reader = Some(ReaderPrefs { mode: "vertical".into(), ..ReaderPrefs::default() });
    dup.hidden_scanlators = vec!["BadScan".into()];
    dup.scanlators_chosen = true;

    let mut series = vec![Arc::new(old), Arc::new(dup)];
    assert!(follow_rename_slice(&mut series, "1", "/old", Some("/new"), &chs("new")));
    assert!(!series[1].kept(), "unsynced merged duplicate must not remain a ghost");
    assert!(series[0].marks.contains_key(&format!("{MERGED_KEY_PREFIX}2\u{1}t/sec/1")));
    assert!(!series[0].marks.contains_key("t/new/1"));
    assert_eq!(series[0].tracks.len(), 1);
    assert_eq!(series[0].hidden_scanlators, vec!["BadScan".to_string()]);
    assert!(series[0].scanlators_chosen);
}

#[test]
fn moved_chapters_leaves_secondary_merged_chapters_untouched() {
    let mut s = Series::new("p1".into(), "Primary".into(), json!({ "url": "/s", "title": "S" }));
    s.chapters = Arc::new(vec![
        json!({ "url": "old/ch-1", "chapterNumber": 1.0, "scanlator": "G", "dateUpload": 100 }),
        json!({ "url": "sec/ch-1", "_sourceId": "s2", "chapterNumber": 1.0, "scanlator": "G", "dateUpload": 100 }),
    ]);
    let new = vec![json!({ "url": "new/ch-1", "chapterNumber": 1.0, "scanlator": "G", "dateUpload": 100 })];
    move_chapters(&mut s, &new);
    assert_eq!(s.chapters[0]["url"].as_str(), Some("new/ch-1"));
    assert_eq!(s.chapters[1]["url"].as_str(), Some("sec/ch-1"));
}

#[test]
fn find_series_arc_prefers_in_library_over_history_site_url() {
    let mut hist = Series::new("1".into(), "S".into(), json!({ "url": "/old", "siteUrl": "/same" }));
    hist.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "".into(), page: 1, pages: 10, at: 5 });
    let mut lib = Series::new("1".into(), "S".into(), json!({ "url": "/live", "siteUrl": "/same" }));
    lib.in_library = true;
    let series = vec![Arc::new(hist), Arc::new(lib)];
    assert_eq!(find_series_arc(&series, "1", "/same"), Some(1));
}

#[test]
fn category_undo_restores_paused_and_auto_download_flags() {
    let dir = std::env::temp_dir().join(format!("kuro-cat-undo-61e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::load(dir.join("library.json"));
    store.test_setup(
        vec![Category { id: 7, name: "Fav".into(), order: 0, flags: 0, uid: 0, version: 0, modified: 0 }],
        vec![],
        |p| {
            p.paused_categories = vec![7];
            p.auto_categories = vec![NO_CATEGORY, 7];
        },
    );
    let undo = store.snapshot_and_drop_category(7).unwrap();
    assert!(!store.prefs().paused_categories.contains(&7));
    assert!(!store.prefs().auto_categories.contains(&7));
    assert!(store.apply_restore_category(undo));
    assert!(store.prefs().paused_categories.contains(&7));
    assert!(store.prefs().auto_categories.contains(&NO_CATEGORY));
    assert!(store.prefs().auto_categories.contains(&7));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_backup_restores_pauses_auto_cats_and_series_override() {
    let dir_src = std::env::temp_dir().join(format!("kuro-jb-src-61e-{}", std::process::id()));
    let dir_dst = std::env::temp_dir().join(format!("kuro-jb-dst-61e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir_src);
    let _ = std::fs::remove_dir_all(&dir_dst);
    std::fs::create_dir_all(&dir_src).unwrap();
    std::fs::create_dir_all(&dir_dst).unwrap();
    let mut src = Store::load(dir_src.join("library.json"));
    let mut s_src = Series::new("s1".into(), "One".into(), json!({ "url": "/m", "title": "M" }));
    s_src.in_library = true;
    s_src.auto_download = Some(true);
    src.test_setup(
        vec![Category { id: 3, name: "Reads".into(), order: 0, flags: 0, uid: 0, version: 0, modified: 0 }],
        vec![s_src],
        |p| {
            p.paused_sources = vec!["s1".into()];
            p.paused_categories = vec![3];
            p.auto_categories = vec![NO_CATEGORY, 3];
        },
    );
    let (bytes, _) = src.backup_json_snapshot().build_json().unwrap();
    let mut dst = Store::load(dir_dst.join("library.json"));
    let mut s_dst = Series::new("s1".into(), "One".into(), json!({ "url": "/m", "title": "M" }));
    s_dst.in_library = true;
    dst.test_setup(
        vec![Category { id: 9, name: "Reads".into(), order: 0, flags: 0, uid: 0, version: 0, modified: 0 }],
        vec![s_dst],
        |_| {},
    );
    dst.apply_json_restore(bytes).unwrap();
    assert_eq!(dst.prefs().paused_sources, vec!["s1".to_string()]);
    assert_eq!(dst.prefs().paused_categories, vec![9]);
    assert!(dst.prefs().auto_categories.contains(&NO_CATEGORY));
    assert!(dst.prefs().auto_categories.contains(&9));
    assert_eq!(dst.get("s1", "/m").unwrap().auto_download, Some(true));
    let _ = std::fs::remove_dir_all(&dir_src);
    let _ = std::fs::remove_dir_all(&dir_dst);
}

#[test]
fn should_update_series_skips_status_2_4_and_5() {
    let dir = std::env::temp_dir().join(format!("kuro-upd-st-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::load(dir.join("library.json"));
    store.edit_prefs_direct(|p| p.update_skip_completed = true);
    for (status, expected) in [(1, true), (2, false), (4, false), (5, false), (6, true)] {
        let s = Series::new("1".into(), "S".into(), json!({ "url": format!("/s{status}"), "status": status }));
        assert_eq!(store.should_update_series(&s), expected, "status {status}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clear_override_if_missing_only_purges_removed_series() {
    let dir = std::env::temp_dir().join(format!("kuro-clr-ov-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::load(dir.join("library.json"));
    let kept = ("1".to_string(), "/kept".to_string());
    let gone = ("1".to_string(), "/gone".to_string());
    let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/kept", "title": "Kept" }));
    s.in_library = true;
    store.test_setup(vec![], vec![s], |p| {
        p.library_options.series_chapter_sorts.insert(LibraryOptions::series_key(&kept.0, &kept.1), (1, false));
        p.library_options.series_chapter_sorts.insert(LibraryOptions::series_key(&gone.0, &gone.1), (1, true));
    });
    store.overrides.insert(kept.clone(), SeriesOverride { title: "Custom Kept".into(), ..Default::default() });
    store.overrides.insert(gone.clone(), SeriesOverride { title: "Custom Gone".into(), ..Default::default() });

    store.clear_override_if_missing(&kept);
    store.clear_override_if_missing(&gone);

    assert!(store.overrides.contains_key(&kept), "live series override stays");
    assert!(store.prefs().library_options.series_chapter_sorts.contains_key(&LibraryOptions::series_key(&kept.0, &kept.1)));
    assert!(!store.overrides.contains_key(&gone), "purged series override removed");
    assert!(!store.prefs().library_options.series_chapter_sorts.contains_key(&LibraryOptions::series_key(&gone.0, &gone.1)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn merge_refreshed_and_reconcile_once_keeps_migrated_primary_state() {
    let mut target = Series::new("2".into(), "Source B".into(), json!({ "url": "/s/b", "title": "Alpha" }));
    let prev = Arc::new(vec![json!({ "url": "/ch/1", "name": "Ch. 1", "chapterNumber": 1., "scanlator": "Sec", "_sourceId": "9" })]);
    target.chapters = prev.clone();
    target.marks.insert("/ch/1".into(), false);
    target.progress = Some(Progress { chapter_url: "/ch/1".into(), chapter_name: "Ch. 1".into(), page: 2, pages: 10, at: 50 });

    let merged = Arc::new(Store::merge_refreshed_chapters(
        "2",
        &prev,
        vec![json!({ "url": "/ch/1", "name": "Ch. 1", "chapterNumber": 1., "scanlator": "Pri" })],
    ));
    target.chapters = merged.clone();
    reconcile_collision_keys(&mut target, &prev, &merged);
    // Write primary migrated state AFTER the single reconcile (what `update_for_migrate` preserves).
    target.marks.insert("/ch/1".into(), true);
    target.set_progress(Progress { chapter_url: "/ch/1".into(), chapter_name: "Ch. 1".into(), page: 7, pages: 12, at: 200 });

    assert_eq!(target.marks.get("/ch/1"), Some(&true), "primary read mark stays on bare key");
    assert_eq!(target.marks.get("\u{1}m:9\u{1}/ch/1"), Some(&false), "secondary unread mark moved cleanly");
    assert_eq!(target.progress.as_ref().map(|p| (p.chapter_url.as_str(), p.page)), Some(("/ch/1", 7)));
}
