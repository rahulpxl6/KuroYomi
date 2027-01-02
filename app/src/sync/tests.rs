use super::proto::*;
use super::syncyomi_v1::*;
use super::syncyomi_v2::*;
use super::tachibk::*;
use super::*;
use crate::store::{Category, Progress, Series, Store, Track, now_ms};
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

    fn categories() -> Vec<Category> {
        (0..100).map(|n| Category {
            id: n + 1,
            name: format!("Category {n}"),
            order: n,
            flags: 0,
            uid: n,
            version: 1,
            modified: 1,
        }).collect()
    }

    fn series() -> Series {
        let mut s = Series::new("7537715367149829912".into(), "Comix".into(), json!({ "url": "/m", "title": "T" }));
        s.chapters = Arc::new((0..4).rev().map(|i| json!({ "url": format!("/c{i}"), "name": format!("Ch.{i}") })).collect());
        s
    }

    #[test]
    fn every_upload_carries_the_category_list() {
        let dir = std::env::temp_dir().join(format!("nano-upload-categories-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cats = categories()[..3].to_vec();
        let mut s = series();
        s.in_library = true;
        s.categories = vec![1];
        s.sync = Some(Meta { sent: Snapshot::of(&s, &cats) });
        // Only the series changed category
        s.categories = vec![3];
        std::fs::write(dir.join("library.json"), json!({ "series": [s], "categories": cats }).to_string()).unwrap();
        let store = Store::load(dir.join("library.json"));
        let body = store.sync_outgoing(false).body;
        let manga = Msg::parse(body.all(B_MANGA).next().unwrap()).unwrap();
        let sent: Vec<(i64, i64)> = body.all(B_CATEGORIES).filter_map(Msg::parse).map(|c| (c.int(CAT_ORDER), c.int(CAT_VERSION))).collect();
        assert_eq!(manga.ints(M_CATEGORIES), [2]);
        assert!(!store.categories_changed());
        assert_eq!(sent, [(0, 1), (1, 1), (2, 1)], "all of them, at their own versions so the server keeps its copies");
    }

    #[test]
    fn a_category_made_here_is_stamped_and_its_series_go_up_again() {
        let dir = std::env::temp_dir().join(format!("nano-stamp-category-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Already uploaded without a stamp, so the phone dropped it
        let cats = vec![Category { modified: 0, ..categories()[1].clone() }];
        let mut s = series();
        s.in_library = true;
        s.categories = vec![2];
        s.sync = Some(Meta { sent: Snapshot::of(&s, &cats) });
        std::fs::write(dir.join("library.json"), json!({ "series": [s], "categories": cats }).to_string()).unwrap();
        let mut store = Store::load(dir.join("library.json"));
        let mut server = new_manga(&s);
        server.set_int(M_VERSION, 5);
        Raw { manga: server, ..Default::default() }.save(&store.sync_dir(), &s.source, s.url());

        let phone_synced = now_ms() - 60_000;
        assert!(store.sync_dirty());
        let body = store.sync_outgoing(false).body;
        let cat = Msg::parse(body.all(B_CATEGORIES).next().unwrap()).unwrap();
        // TachiyomiSY only adds a category newer than its last sync
        assert!(cat.int(CAT_MODIFIED) * 1000 > phone_synced);
        assert_eq!(cat.int(CAT_VERSION), 2);
        let manga = Msg::parse(body.all(B_MANGA).next().unwrap()).unwrap();
        assert_eq!((manga.ints(M_CATEGORIES), manga.int(M_VERSION)), (vec![1], 6));

        store.take_categories(reply_from(&body, 1, false).categories, Some(&cats));
        assert_eq!(store.categories()[0].modified, cat.int(CAT_MODIFIED), "kept, so it isn't stamped twice");
    }

    #[test]
    fn a_deleted_category_makes_a_sync_and_goes_up_by_its_uid() {
        let dir = std::env::temp_dir().join(format!("nano-deleted-category-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("library.json"), json!({ "series": [], "categories": categories()[..1], "deleted_category_uids": [22] }).to_string()).unwrap();
        let store = Store::load(dir.join("library.json"));
        assert!(store.sync_dirty());
        assert_eq!(store.sync_outgoing(false).deleted, [22]);
    }

    /// The headers `merge` sends.
    fn merge_headers(full: bool, deleted: &[i64]) -> String {
        use std::io::BufRead;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(conn.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                head.push_str(&line.to_lowercase());
            }
            std::io::copy(&mut reader.take(length), &mut std::io::sink()).unwrap();
            conn.write_all(b"HTTP/1.1 200 OK\r\nX-Sync-Cursor: 7\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            head
        });
        let cfg = Config { host, key: "k".into(), device_id: "d".into(), ..Default::default() };
        merge(&cfg, &Msg::default(), full, deleted).unwrap();
        server.join().unwrap()
    }

    #[test]
    fn a_merge_names_the_fields_it_knows_and_the_categories_deleted() {
        let head = merge_headers(false, &[22, 33]);
        assert!(head.contains("x-sync-deleted-categories: 22,33\r\n"), "{head}");
        assert!(head.contains("x-sync-known-fields: manga=1-17,19-536870911\r\n"), "{head}");
        assert!(head.contains("x-sync-full: false\r\n"), "{head}");
        assert!(!merge_headers(false, &[]).contains("x-sync-deleted-categories"));
    }

    #[test]
    fn a_full_merge_says_so_and_starts_from_the_beginning() {
        let head = merge_headers(true, &[]);
        assert!(head.contains("x-sync-full: true\r\n") && head.contains("x-sync-cursor: 0\r\n"), "{head}");
    }

    #[test]
    fn a_full_upload_sends_the_series_the_server_may_have_lost_as_it_had_them() {
        let dir = std::env::temp_dir().join(format!("nano-full-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cats = categories()[..1].to_vec();
        let mut s = series();
        s.in_library = true;
        s.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "Ch.1".into(), page: 2, pages: 9, at: 5000 });
        s.sync = Some(Meta { sent: Snapshot::of(&s, &cats) });
        // The server's copy
        let mut raw = Raw { manga: new_manga(&s), chapters: HashMap::new() };
        raw.manga.set_int(M_VERSION, 4);
        for (url, read) in [("/c0", true), ("/c1", false)] {
            let mut c = new_chapter(&json!({ "url": url, "name": url }), 0);
            c.set_int(C_VERSION, 3);
            c.set_int(C_READ, read as i64);
            raw.chapters.insert(url.into(), c);
        }
        raw.save(&dir.join("sync"), &s.source, s.url());
        std::fs::write(dir.join("library.json"), json!({ "series": [s], "categories": cats }).to_string()).unwrap();
        let store = Store::load(dir.join("library.json"));

        let delta = store.sync_outgoing(false);
        assert_eq!(delta.body.all(B_MANGA).count(), 0, "nothing changed, so a normal sync sends nothing");

        let full = store.sync_outgoing(true);
        assert!(full.sent.is_empty(), "what was already marked as sent stays that way");
        let manga = Msg::parse(full.body.all(B_MANGA).next().unwrap()).unwrap();
        assert_eq!(manga.int(M_VERSION), 4);
        let chapters: Vec<(String, i64)> = manga.all(M_CHAPTERS).filter_map(Msg::parse).map(|c| (c.str(C_URL), c.int(C_VERSION))).collect();
        assert_eq!(chapters.len(), 2);
        assert!(chapters.iter().all(|(_, v)| *v == 3), "at their own versions, so a server that has them newer keeps its own");
        let history = Msg::parse(manga.all(M_HISTORY).next().unwrap()).unwrap();
        assert_eq!((history.str(H_URL), history.int(H_READ_AT)), ("/c1".to_string(), 5000));
        assert_eq!(full.body.all(B_CATEGORIES).count(), 1);
    }

    #[test]
    fn the_old_file_does_not_undo_a_removal_the_new_sync_already_took() {
        let mut s = series();
        s.in_library = true;
        let file = outgoing(&s, None, 1000, &categories()).0;
        s.sync1 = Some(Meta { sent: Snapshot::of(&s, &categories()) });
        s.in_library = false;
        s.sync = Some(Meta { sent: Snapshot::of(&s, &categories()) });
        assert!(s.kept(), "dropping it here would let the old file add it back");
        let mut list = vec![s];
        merge_series(&mut list, &file, None, &HashMap::new(), true, &categories()).unwrap();
        assert!(!list[0].in_library && unsent_v1(&list[0]));
    }

    #[test]
    fn a_reply_merges_around_what_changed_here_while_it_was_on_the_way() {
        let mut s = series();
        s.in_library = true;
        s.bookmarks.insert("/c0".into());
        let (_, raw) = outgoing(&s, None, 1000, &categories());
        s.sync = Some(Meta { sent: Snapshot::of(&s, &categories()) });
        // Here a chapter is read and a bookmark removed, while the phone bookmarks another
        s.mark(&["/c1".to_string()], true);
        s.bookmarks.remove("/c0");
        let mut reply = raw.manga.clone();
        for (url, order) in [("/c0", 3), ("/c3", 0)] {
            let mut c = raw.chapters.get(url).cloned().unwrap_or_else(|| new_chapter(&s.chapters[order], order));
            c.set_int(C_BOOKMARK, 1);
            reply.push(M_CHAPTERS, &c);
        }
        let mut list = vec![s];
        let (_, raw) = merge_series(&mut list, &reply, Some(raw), &HashMap::new(), false, &categories()).unwrap();
        assert!(list[0].bookmarks.contains("/c3") && !list[0].bookmarks.contains("/c0"));
        assert_eq!(list[0].marks.get("/c1"), Some(&true));
        let (out, _) = outgoing(&list[0], Some(raw), 2000, &categories());
        let sent: HashMap<String, Msg> = out.all(M_CHAPTERS).filter_map(Msg::parse).map(|c| (c.str(C_URL), c)).collect();
        // Chapters that came with the reply go back as they were unless they changed here
        assert!(sent.get("/c3").and_then(|c| c.bool(C_BOOKMARK)).unwrap_or(true));
        assert_eq!(sent["/c0"].bool(C_BOOKMARK), Some(false));
        assert_eq!(sent["/c1"].bool(C_READ), Some(true));
    }

    #[test]
    fn wire_round_trip_keeps_unknown_fields() {
        let mut m = Msg::default();
        m.set_int(1, 7537715367149829912);
        m.set_str(2, "/m");
        m.0.push((18, Val::Bytes(vec![8, 1]))); // a tracker Nano doesn't read
        m.set(9000, Val::Fixed64(42));
        let back = Msg::parse(&m.encode()).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.int(1), 7537715367149829912);
    }

    #[test]
    fn server_progress_comes_in_and_local_changes_go_out_on_its_bytes() {
        // The phone's copy: in the library, reading /c1 at page 3, /c0 read, plus a tracker.
        let mut ch0 = Msg::default();
        ch0.set_str(C_URL, "/c0");
        ch0.set_int(C_READ, 1);
        ch0.set_int(C_VERSION, 5);
        let mut ch1 = Msg::default();
        ch1.set_str(C_URL, "/c1");
        ch1.set_str(C_NAME, "Ch.1");
        ch1.set_int(C_PAGE, 3);
        ch1.set_int(5, 1); // bookmarked
        ch1.set_int(C_VERSION, 2);
        let mut h = Msg::default();
        h.set_str(H_URL, "/c1");
        h.set_int(H_READ_AT, 1000);
        let mut m = new_manga(&series());
        m.set_int(M_FAVORITE, 1);
        m.set_int(M_VERSION, 9);
        m.0.push((18, Val::Bytes(vec![8, 1])));
        m.push(M_CHAPTERS, &ch0);
        m.push(M_CHAPTERS, &ch1);
        m.push(M_HISTORY, &h);

        let mut list = vec![];
        let (_, raw) = incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        let s = &mut list[0];
        assert!(s.in_library);
        assert_eq!(s.progress.as_ref().map(|p| (p.chapter_url.as_str(), p.page)), Some(("/c1", 3)));
        assert!(!dirty(s, &categories()), "nothing changed here");

        // Read on into /c2 here.
        s.chapters = series().chapters;
        s.mark(&["/c1".into()], true);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "Ch.2".into(), page: 1, pages: 10, at: 4000 });
        assert!(dirty(s, &categories()));
        let (out, _) = outgoing(s, Some(raw), 5000, &categories());
        assert_eq!(out.int(M_VERSION), 9, "the series itself didn't change");
        assert!(out.all(18).next().is_some(), "tracker kept");
        let chs: Vec<Msg> = out.all(M_CHAPTERS).filter_map(Msg::parse).collect();
        let by = |u: &str| chs.iter().find(|c| c.str(C_URL) == u).cloned();
        let c1 = by("/c1").expect("/c1 now read");
        assert_eq!((c1.bool(C_READ), c1.int(5), c1.int(C_VERSION)), (Some(true), 1, 3), "bookmark kept, version bumped");
        assert_eq!(by("/c2").map(|c| c.int(C_PAGE)), Some(1));
        assert!(by("/c0").is_none(), "already read there");
        assert!(by("/c3").is_none());
        let hist = Msg::parse(out.all(M_HISTORY).next().unwrap()).unwrap();
        assert_eq!((hist.str(H_URL), hist.int(H_READ_AT)), ("/c2".into(), 4000));
    }

    #[test]
    fn clearing_history_blocks_older_server_progress_and_allows_newer() {
        let mut h = Msg::default();
        h.set_str(H_URL, "/c1");
        h.set_int(H_READ_AT, 1000);
        let mut m = new_manga(&series());
        m.set_int(M_FAVORITE, 1);
        m.push(M_HISTORY, &h);

        let mut list = vec![];
        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        assert!(list[0].progress.is_some());

        let mut arc_list: Vec<std::sync::Arc<Series>> = list.into_iter().map(std::sync::Arc::new).collect();
        crate::store::clear_progress_for(&mut arc_list, "7537715367149829912", "/m", 2000);
        let mut list: Vec<Series> = arc_list.into_iter().map(|a| (*a).clone()).collect();
        assert!(list[0].progress.is_none());

        // Older server history does not resurrect cleared progress.
        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        assert!(list[0].progress.is_none());

        // Newer progress after the clear comes in normally.
        let mut newer_h = Msg::default();
        newer_h.set_str(H_URL, "/c2");
        newer_h.set_int(H_READ_AT, 3000);
        let mut newer_m = new_manga(&series());
        newer_m.set_int(M_FAVORITE, 1);
        newer_m.push(M_HISTORY, &newer_h);
        incoming(&mut list, &newer_m, None, &HashMap::new(), false, &categories()).unwrap();
        assert_eq!(
            list[0].progress.as_ref().map(|p| p.chapter_url.as_str()),
            Some("/c2")
        );
    }

    #[test]
    fn clear_then_sync_then_undo_restores_progress_and_tombstone() {
        let mut h = Msg::default();
        h.set_str(H_URL, "/c1");
        h.set_int(H_READ_AT, 1000);
        let mut m = new_manga(&series());
        m.set_int(M_FAVORITE, 1);
        m.push(M_HISTORY, &h);

        let mut list = vec![];
        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        let mut arc_list: Vec<std::sync::Arc<Series>> = list.into_iter().map(std::sync::Arc::new).collect();
        let cleared =
            crate::store::clear_progress_for(&mut arc_list, "7537715367149829912", "/m", 2000).unwrap();
        let mut list: Vec<Series> = arc_list.into_iter().map(|a| (*a).clone()).collect();

        // Sync runs while cleared: old server progress stays blocked.
        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        assert!(list[0].progress.is_none());
        assert_eq!(list[0].history_cleared_at, 2000);

        // Undo restores the pre-clear progress and pre-clear tombstone.
        let mut arc_list: Vec<std::sync::Arc<Series>> = list.into_iter().map(std::sync::Arc::new).collect();
        crate::store::restore_progress_entries(&mut arc_list, vec![cleared]);
        let mut list: Vec<Series> = arc_list.into_iter().map(|a| (*a).clone()).collect();
        assert_eq!(
            list[0]
                .progress
                .as_ref()
                .map(|p| (p.chapter_url.as_str(), p.at)),
            Some(("/c1", 1000))
        );
        assert_eq!(list[0].history_cleared_at, 0);

        // Progress newer than the restored 1000 (still below the old 2000 clear) is accepted again.
        let mut mid_h = Msg::default();
        mid_h.set_str(H_URL, "/c2");
        mid_h.set_int(H_READ_AT, 1500);
        let mut mid_m = new_manga(&series());
        mid_m.push(M_HISTORY, &mid_h);
        incoming(&mut list, &mid_m, None, &HashMap::new(), false, &categories()).unwrap();
        assert_eq!(
            list[0]
                .progress
                .as_ref()
                .map(|p| (p.chapter_url.as_str(), p.at)),
            Some(("/c2", 1500))
        );
    }

    #[test]
    fn tracks_use_mihons_tracking_field() {
        // The phone tracks it on MyAnimeList (with a field Nano doesn't know) and on Komga (unhandled).
        let mut mal = Msg::default();
        mal.set_int(T_SYNC_ID, 1);
        mal.set_int(T_MEDIA_ID, 2);
        mal.set(T_LAST_READ, Val::Fixed32(4f32.to_bits()));
        mal.set_int(T_STATUS, 1);
        mal.set_int(500, 7);
        let mut komga = Msg::default();
        komga.set_int(T_SYNC_ID, 6);
        komga.set_int(T_MEDIA_ID, 9);
        let mut m = new_manga(&series());
        m.set_int(M_FAVORITE, 1);
        m.set_int(M_VERSION, 3);
        m.push(M_TRACKING, &mal);
        m.push(M_TRACKING, &komga);
        let mut list = vec![];
        let (_, raw) = incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        let s = &mut list[0];
        assert_eq!(s.tracks.len(), 1, "only the trackers Nano handles");
        assert_eq!((s.tracks[0].media_id, s.tracks[0].last_read), (2, 4.));
        assert!(!dirty(s, &categories()));

        s.tracks[0].last_read = 6.;
        s.tracks.push(Track { tracker: 2, media_id: 30, status: 5, ..Track::default() });
        let (out, _) = outgoing(s, Some(raw), 5000, &categories());
        assert_eq!(out.int(M_VERSION), 4);
        let sent: Vec<Msg> = out.all(M_TRACKING).filter_map(Msg::parse).collect();
        let by = |id: i64| sent.iter().find(|e| e.int(T_SYNC_ID) == id).cloned().unwrap();
        assert_eq!(sent.len(), 3);
        assert_eq!((by(1).f32(T_LAST_READ), by(1).int(500)), (6., 7), "unknown field kept");
        assert_eq!(by(6), komga);
        assert_eq!((by(2).int(T_MEDIA_ID), by(2).int(T_STATUS)), (30, 5));
    }

    #[test]
    fn marks_and_bookmarks_use_mihons_chapter_fields() {
        // The phone read /c3 and bookmarked /c2, and we're reading /c1.
        let mut ch3 = Msg::default();
        ch3.set_str(C_URL, "/c3");
        ch3.set_int(C_READ, 1);
        let mut ch2 = Msg::default();
        ch2.set_str(C_URL, "/c2");
        ch2.set_int(C_BOOKMARK, 1);
        let mut m = new_manga(&series());
        m.push(M_CHAPTERS, &ch3);
        m.push(M_CHAPTERS, &ch2);
        let mut list = vec![series()];
        list[0].in_library = true;
        list[0].progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "".into(), page: 0, pages: 5, at: 1 });
        let (_, raw) = incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        let s = &mut list[0];
        assert_eq!(s.marks.get("/c3"), Some(&true), "read on the phone, so read here too");
        assert!(s.bookmarks.contains("/c2"));

        // Here: unread /c3 again, bookmark /c0, unbookmark /c2.
        s.mark(&["/c3".into()], false);
        s.mark(&["/c0".into()], true);
        s.toggle_bookmark("/c0");
        s.toggle_bookmark("/c2");
        let (out, _) = outgoing(s, Some(raw), 9000, &categories());
        let chs: Vec<Msg> = out.all(M_CHAPTERS).filter_map(Msg::parse).collect();
        let by = |u: &str| chs.iter().find(|c| c.str(C_URL) == u).cloned();
        assert_eq!(by("/c3").map(|c| (c.bool(C_READ), c.int(C_VERSION))), Some((Some(false), 1)));
        assert_eq!(by("/c0").and_then(|c| c.bool(C_BOOKMARK)), Some(true));
        assert_eq!(by("/c2").and_then(|c| c.bool(C_BOOKMARK)), Some(false));
        // /c0 is before the current chapter, so it goes up as read too, as Mihon would show it.
        assert_eq!(by("/c0").and_then(|c| c.bool(C_READ)), Some(true));
    }

    #[test]
    fn categories_read_packed_or_not_and_go_out_one_per_entry() {
        let mut m = new_manga(&series());
        m.set_int(M_FAVORITE, 1);
        m.0.push((M_CATEGORIES, Val::Varint(2)));
        m.0.push((M_CATEGORIES, Val::Bytes(vec![5, 7]))); // packed, as a Go server writes it
        assert_eq!(m.ints(M_CATEGORIES), [2, 5, 7]);

        let mut list = vec![];
        let (_, raw) = incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        let s = &mut list[0];
        assert_eq!(s.categories, [3, 6, 8]); // NanoYomi category ids
        assert_eq!(s.sync.as_ref().unwrap().sent.categories, [3, 6, 8]);
        assert!(!dirty(s, &categories()));
        s.categories = vec![3];
        assert!(dirty(s, &categories()));
        let (out, _) = outgoing(s, Some(raw), 1000, &categories());
        assert_eq!(out.ints(M_CATEGORIES), [2]); // Mihon category orders
        assert!(out.0.iter().all(|(k, v)| *k != M_CATEGORIES || matches!(v, Val::Varint(_))), "Mihon's unpacked form");
    }

    #[test]
    fn category_reordering_marks_series_dirty_and_updates_outgoing_orders() {
        let mut s = series();
        s.categories = vec![1, 2];

        let original_categories = categories();

        s.sync = Some(Meta {
            sent: Snapshot::of(&s, &original_categories),
        });

        assert!(!dirty(&s, &original_categories));
        assert!(!unsent(&s));

        let mut reordered_categories = original_categories.clone();
        reordered_categories[0].order = 1;
        reordered_categories[1].order = 0;

        assert_eq!(s.categories, [1, 2]);
        assert!(dirty(&s, &reordered_categories));
        assert!(!unsent(&s));

        let (out, _) = outgoing(&s, None, 1000, &reordered_categories);
        assert_eq!(out.ints(M_CATEGORIES), [1, 0]);
    }

    #[test]
    fn backups_carry_every_chapter_and_restore_to_the_same_series() {
        let mut s = series();
        s.in_library = true;
        s.added_at = 1234;
        s.categories = vec![2];
        s.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "Ch.1".into(), page: 4, pages: 9, at: 777 });
        s.mark(&["/c0".into()], true);
        s.bookmarks.insert("/c3".into());
        s.tracks.push(Track { tracker: 2, media_id: 30, status: 1, ..Track::default() });
        let m = backup_manga(&s, None, &categories());
        let chs: Vec<Msg> = m.all(M_CHAPTERS).filter_map(Msg::parse).collect();
        assert_eq!(chs.len(), 4, "unread chapters too, as Mihon expects");
        let by = |u: &str| chs.iter().find(|c| c.str(C_URL) == u).cloned().unwrap();
        assert_eq!((by("/c0").bool(C_READ), by("/c3").bool(C_READ)), (Some(true), Some(false)));
        assert_eq!(by("/c1").int(C_PAGE), 4);

        let mut list = vec![];
        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        let back = &list[0];
        assert!(back.in_library);
        assert_eq!((back.added_at, back.categories.clone()), (1234, vec![2]));
        assert_eq!(back.progress.as_ref().map(|p| (p.chapter_url.as_str(), p.page, p.at)), Some(("/c1", 4, 777)));
        assert!(back.bookmarks.contains("/c3"));
        assert_eq!(back.tracks.len(), 1);
        assert_eq!(back.chapters.len(), 4);
    }

    #[test]
    fn restoring_an_old_backup_removes_nothing() {
        // The backup has the series out of the library, in category 1.
        let mut old = series();
        old.categories = vec![1];
        old.progress = Some(Progress { chapter_url: "/c3".into(), chapter_name: "".into(), page: 0, pages: 5, at: 10 });
        let m = backup_manga(&old, None, &categories());
        // Here it's in the library, in category 2, read further.
        let mut here = series();
        here.in_library = true;
        here.categories = vec![2];
        here.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "".into(), page: 2, pages: 5, at: 99 });
        here.marks.insert("/c0".into(), true);
        here.bookmarks.insert("/c2".into());
        let mut list = vec![here];
        assert_eq!(restore_series(&mut list, &[m], &HashMap::new(), &categories()), 1);
        assert!(list[0].in_library);
        assert_eq!(list[0].categories, [2, 1]);
        assert_eq!(list[0].progress.as_ref().map(|p| p.chapter_url.as_str()), Some("/c1"), "newer progress kept");
        assert_eq!(list[0].marks.get("/c0"), Some(&true), "read here stays read");
        assert!(list[0].bookmarks.contains("/c2"));
        assert!(list[0].sync.is_none(), "still unsynced, so it goes up next sync");
    }

    #[test]
    fn history_only_series_stay_on_the_server() {
        let mut m = new_manga(&series());
        m.set_int(M_FAVORITE, 0);
        let mut h = Msg::default();
        h.set_str(H_URL, "/c1");
        h.set_int(H_READ_AT, 1000);
        m.push(M_HISTORY, &h);
        let mut list = vec![];
        assert!(incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).is_none());
        assert!(list.is_empty());
        let (ix, _) =
            incoming(&mut list, &m, None, &HashMap::new(), true, &categories()).expect("a restore keeps history");
        assert!(!list[ix].in_library && list[ix].progress.is_some());
    }

    #[test]
    fn omitted_favorite_in_v2_does_not_phantom_add_or_wipe_library() {
        // Unknown series with omitted M_FAVORITE in v2 must NOT be phantom-added as favorite.
        let mut omitted = new_manga(&series());
        let mut h = Msg::default();
        h.set_str(H_URL, "/c1");
        h.set_int(H_READ_AT, 1000);
        omitted.push(M_HISTORY, &h);
        let mut list = vec![];
        assert!(incoming(&mut list, &omitted, None, &HashMap::new(), false, &categories()).is_none());
        assert!(list.is_empty());

        // Existing in-library series with omitted M_FAVORITE in a partial v2 update stays in library.
        let mut existing = series();
        existing.in_library = true;
        list.push(existing);
        incoming(&mut list, &omitted, None, &HashMap::new(), false, &categories()).unwrap();
        assert!(list[0].in_library);

        // Existing non-library series with omitted M_FAVORITE in v2 stays non-library.
        list[0].in_library = false;
        incoming(&mut list, &omitted, None, &HashMap::new(), false, &categories()).unwrap();
        assert!(!list[0].in_library);

        // v1/backup still defaults omitted M_FAVORITE to true (Kotlin BackupManga default).
        let mut v1_list = vec![];
        let (ix, _) = incoming_from(&mut v1_list, &omitted, None, &HashMap::new(), false, true, &categories()).unwrap();
        assert!(v1_list[ix].in_library);
    }

    #[test]
    fn hidden_scanlator_marks_and_bookmarks_still_sync() {
        let mut s = series();
        s.chapters = Arc::new(vec![
            json!({ "url": "/c-hid", "name": "Ch.1", "scanlator": "HiddenGroup", "chapterNumber": 1.0 }),
            json!({ "url": "/c-vis", "name": "Ch.1", "scanlator": "ShownGroup", "chapterNumber": 1.0 }),
        ]);
        s.scanlators_chosen = true;
        s.hidden_scanlators = vec!["HiddenGroup".into()];
        s.marks.insert("/c-hid".into(), true);
        s.bookmarks.insert("/c-hid".into());
        let (out, _) = outgoing(&s, None, 5000, &categories());
        let chs: Vec<Msg> = out.all(M_CHAPTERS).filter_map(Msg::parse).collect();
        let hid = chs.iter().find(|c| c.str(C_URL) == "/c-hid").expect("hidden scanlator chapter must still sync");
        assert_eq!(hid.bool(C_READ), Some(true));
        assert_eq!(hid.bool(C_BOOKMARK), Some(true));
    }

    #[test]
    fn gunzip_rejects_oversized_payloads() {
        let compressed = gzip(&vec![b'A'; 4096]).unwrap();
        assert!(gunzip_capped(compressed.clone(), 1024).is_err());
        assert_eq!(gunzip_capped(compressed, 8192).unwrap().len(), 4096);
        assert!(gunzip_capped(vec![b'B'; 200], 100).is_err());
    }
    #[test]
    fn the_old_file_keeps_everything_else_and_takes_our_reads() {
        // The phone's file has /m with /c0 read, another series, and an unknown top-level field.
        let mut c0 = Msg::default();
        c0.set_str(C_URL, "/c0");
        c0.set_int(C_READ, 1);
        let mut c9 = Msg::default();
        c9.set_str(C_URL, "/c9");
        let mut phone = new_manga(&series());
        phone.set_int(M_VERSION, 4);
        phone.push(M_CHAPTERS, &c0);
        phone.push(M_CHAPTERS, &c9);
        let mut other = Msg::default();
        other.set_int(M_SOURCE, 1);
        other.set_str(M_URL, "/other");
        let mut remote = Msg::default();
        remote.push(B_MANGA, &phone);
        remote.push(B_MANGA, &other);
        remote.0.push((105, Val::Bytes(vec![1, 2, 3])));

        let mut list = vec![];
        incoming_from(&mut list, &phone, None, &HashMap::new(), false, true, &categories()).unwrap();
        let s = &mut list[0];
        assert!(!dirty1(s, &categories()), "just came from there");
        s.chapters = series().chapters;
        s.mark(&["/c1".into()], true);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "Ch.2".into(), page: 1, pages: 10, at: 4000 });
        assert!(dirty1(s, &categories()));

        let (body, sent) = v1_merge(&list, &remote, 5000, &categories());
        assert_eq!(sent.len(), 1);
        assert_eq!(body.all(B_MANGA).count(), 2, "their other series stays");
        assert_eq!(body.all(105).next(), Some(&[1u8, 2, 3][..]), "unknown top-level field stays");
        let mine = body.all(B_MANGA).filter_map(Msg::parse).find(|m| m.str(M_URL) == "/m").unwrap();
        let urls: Vec<String> = mine.all(M_CHAPTERS).filter_map(Msg::parse).map(|c| c.str(C_URL)).collect();
        assert!(urls.contains(&"/c0".to_string()) && urls.contains(&"/c9".to_string()), "their chapters stay: {urls:?}");
        let c1 = mine.all(M_CHAPTERS).filter_map(Msg::parse).find(|c| c.str(C_URL) == "/c1").unwrap();
        assert_eq!(c1.bool(C_READ), Some(true), "read before /c2");
        assert_eq!(mine.all(M_HISTORY).count(), 1);
    }

    #[test]
    fn sync_updates_chapter_page_and_keeps_total_pages() {
        let mut s = series();
        s.set_progress(Progress { chapter_url: "/c1".into(), chapter_name: "Ch.1".into(), page: 11, pages: 30, at: 100 });
        let mut list = vec![s];

        let mut ch1 = Msg::default();
        ch1.set_str(C_URL, "/c1");
        ch1.set_str(C_NAME, "Ch.1");
        ch1.set_int(C_PAGE, 20);
        let mut h = Msg::default();
        h.set_str(H_URL, "/c1");
        h.set_int(H_READ_AT, 200);
        let mut m = new_manga(&series());
        m.push(M_CHAPTERS, &ch1);
        m.push(M_HISTORY, &h);

        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        assert_eq!(list[0].chapter_progress.get("/c1"), Some(&crate::store::ChapterProgress { page: 20, pages: 30 }));
    }

    #[test]
    fn sync_unread_clears_stale_chapter_progress() {
        let mut s = series();
        s.set_progress(Progress { chapter_url: "/c1".into(), chapter_name: "Ch.1".into(), page: 11, pages: 30, at: 100 });
        s.marks.insert("/c1".into(), true);
        let mut list = vec![s];

        let mut ch1 = Msg::default();
        ch1.set_str(C_URL, "/c1");
        ch1.set_str(C_NAME, "Ch.1");
        ch1.set_int(C_READ, 0);
        let mut m = new_manga(&series());
        m.push(M_CHAPTERS, &ch1);

        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        assert_eq!(list[0].marks.get("/c1"), None);
        assert!(!list[0].chapter_progress.contains_key("/c1"));
    }

    fn one_chapter(read: bool, bookmark: bool) -> Msg {
        let mut c = Msg::default();
        c.set_str(C_URL, "/c1");
        if read {
            c.set_int(C_READ, 1);
        }
        if bookmark {
            c.set_int(C_BOOKMARK, 1);
        }
        let mut m = new_manga(&series());
        m.push(M_CHAPTERS, &c);
        m
    }

    #[test]
    fn unread_on_another_device_arrives_as_a_missing_flag() {
        for v1 in [false, true] {
            let mut list = vec![series()];
            let (_, raw) = incoming_from(&mut list, &one_chapter(true, true), None, &HashMap::new(), false, v1, &categories()).unwrap();
            assert_eq!(list[0].marks.get("/c1"), Some(&true));
            incoming_from(&mut list, &one_chapter(false, false), Some(raw), &HashMap::new(), false, v1, &categories()).unwrap();
            assert_eq!(list[0].marks.get("/c1"), None);
            assert!(!list[0].bookmarks.contains("/c1"));
        }
    }

    #[test]
    fn a_read_the_server_never_had_survives() {
        let mut s = series();
        s.mark(&["/c1".into()], true);
        let mut list = vec![s];
        let (_, raw) = incoming(&mut list, &one_chapter(false, false), None, &HashMap::new(), false, &categories()).unwrap();
        incoming(&mut list, &one_chapter(false, false), Some(raw), &HashMap::new(), false, &categories()).unwrap();
        assert_eq!(list[0].marks.get("/c1"), Some(&true));
    }

    #[test]
    fn a_library_id_the_server_dropped_is_put_back() {
        let mut track = Msg::default();
        track.set_int(T_SYNC_ID, 1);
        let mut manga = Msg::default();
        manga.push(M_TRACKING, &track);
        let mut body = Msg::default();
        body.push(B_MANGA, &manga);
        assert!(fill_library_ids(&mut body));
        let manga = Msg::parse(body.all(B_MANGA).next().unwrap()).unwrap();
        let track = Msg::parse(manga.all(M_TRACKING).next().unwrap()).unwrap();
        assert_eq!(track.get(T_LIBRARY_ID), Some(&Val::Varint(0)));
        assert!(!fill_library_ids(&mut body));
    }

    #[test]
    fn an_unread_taken_from_one_server_copy_goes_on_to_the_other() {
        let mut s = series();
        s.mark(&["/c1".into()], true);
        let old = Snapshot::of(&s, &categories());
        s.marks.remove("/c1");
        let mut raw = Raw::default();
        raw.update(&one_chapter(true, false));
        let (out, _) = outgoing_since(&s, Some(&old), Some(raw), 1000, &categories());
        let sent = out.all(M_CHAPTERS).filter_map(Msg::parse).find(|c| c.str(C_URL) == "/c1");
        assert_eq!(sent.and_then(|c| c.bool(C_READ)), Some(false));
    }

    #[test]
    fn native_json_backup_round_trips_and_excludes_secrets() {
        let dir = std::env::temp_dir().join(format!("nano-json-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut src_store = Store::load(dir.join("src.json"));
        let mut s = series();
        s.in_library = true;
        s.added_at = 42;
        s.set_progress(Progress { chapter_url: "/c1".into(), chapter_name: "Ch.1".into(), page: 3, pages: 12, at: 500 });
        s.marks.insert("/c1".into(), true);
        s.bookmarks.insert("/c2".into());
        // Category IDs differ from sort order (id=10, order=0; id=20, order=1).
        let src_cats = vec![
            Category { id: 10, name: "Reading".into(), order: 0, flags: 0, uid: 101, version: 1, modified: 10 },
            Category { id: 20, name: "Plan".into(), order: 1, flags: 0, uid: 102, version: 1, modified: 10 },
        ];
        s.categories = vec![20];
        src_store.restore_categories(src_cats);
        // After restore_categories -> adopt, local IDs are assigned sequentially starting at 1 (id=1 Reading order=0, id=2 Plan order=1).
        let plan_id = src_store.categories().into_iter().find(|c| c.name == "Plan").unwrap().id;
        let reading_id = src_store.categories().into_iter().find(|c| c.name == "Reading").unwrap().id;
        // Shift IDs vs order explicitly by adding another category first in target store!
        s.categories = vec![plan_id];
        src_store.apply_series_edit_vec(|list| list.push(s));
        src_store.edit_prefs_direct(|p| {
            p.webdav_pass = "SUPER_SECRET_DAV_PW".into();
            p.privacy_pin_hash = "SUPER_SECRET_PIN_HASH".into();
            p.cbz_password = "SUPER_SECRET_CBZ_PW".into();
            p.gdrive_token = "SUPER_SECRET_GDRIVE_TOK".into();
            p.self_hosted_key = "SUPER_SECRET_SELF_KEY".into();
            p.mangadex_refresh_token = "SUPER_SECRET_MD_RT".into();
            p.proxy_url = "http://user:SUPER_SECRET_PROXY@proxy.example.com:8080".into();
            p.library_options.dynamic_categories.push(crate::store::DynamicCategory {
                id: 1,
                name: "Ongoing Manhwa".into(),
                query: "genre:manhwa status:ongoing".into(),
            });
        });
        assert_ne!(plan_id, reading_id);

        let (raw, count) = src_store.backup_json().unwrap();
        assert_eq!(count, 1);
        let txt = String::from_utf8(raw.clone()).unwrap();
        for secret in [
            "SUPER_SECRET_DAV_PW",
            "SUPER_SECRET_PIN_HASH",
            "SUPER_SECRET_CBZ_PW",
            "SUPER_SECRET_GDRIVE_TOK",
            "SUPER_SECRET_SELF_KEY",
            "SUPER_SECRET_MD_RT",
            "SUPER_SECRET_PROXY",
        ] {
            assert!(!txt.contains(secret), "backup_json leaked secret: {secret}");
        }

        // Target store has an unrelated local category occupying id=1/order=0 so "Plan" gets a different id and order!
        let mut dst_store = Store::load(dir.join("dst.json"));
        dst_store.restore_categories(vec![
            Category { id: 1, name: "Existing".into(), order: 0, flags: 0, uid: 999, version: 1, modified: 1 },
        ]);
        // Also seed a series with history_cleared_at > 500 to verify stale progress stays blocked.
        let mut cleared = series();
        cleared.in_library = true;
        cleared.history_cleared_at = 600;
        dst_store.apply_series_edit_vec(|list| list.push(cleared));
        let (taken, prefs_changed) = dst_store.apply_json_restore(raw.clone()).unwrap();
        assert_eq!(taken, 1);
        assert!(prefs_changed);
        let dst_plan = dst_store.categories().into_iter().find(|c| c.name == "Plan").unwrap();
        assert_ne!(dst_plan.id, dst_plan.order, "test requires id != order");
        let got = dst_store.get(&series().source, series().url()).unwrap();
        assert_eq!(got.categories, vec![dst_plan.id], "series must store matched Category.id, not order");
        assert!(got.progress.is_none(), "progress older than history_cleared_at must stay blocked");
        assert_eq!(got.marks.get("/c1"), Some(&true));
        assert!(got.bookmarks.contains("/c2"));

        // Restore into a fresh store where history is NOT cleared: progress + chapter_progress both restore.
        let mut fresh_store = Store::load(dir.join("fresh.json"));
        fresh_store.restore_categories(vec![
            Category { id: 1, name: "Existing".into(), order: 0, flags: 0, uid: 999, version: 1, modified: 1 },
        ]);
        let (taken2, _) = fresh_store.apply_json_restore(raw).unwrap();
        assert_eq!(taken2, 1);
        let fresh_plan = fresh_store.categories().into_iter().find(|c| c.name == "Plan").unwrap();
        let got2 = fresh_store.get(&series().source, series().url()).unwrap();
        assert_eq!(got2.categories, vec![fresh_plan.id]);
        assert_eq!(got2.progress.as_ref().map(|p| p.page), Some(3));
        assert_eq!(got2.chapter_progress.get("/c1").map(|p| (p.page, p.pages)), Some((3, 12)));
        assert!(got2.marks.get("/c1") == Some(&true));
        assert!(got2.bookmarks.contains("/c2"));
        assert_eq!(fresh_store.prefs().library_options.dynamic_categories.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_seq_etag_handles_strong_weak_and_invalid_values() {
        assert_eq!(parse_seq_etag("\"seq=42\""), Some(42));
        assert_eq!(parse_seq_etag("W/\"seq=42\""), Some(42));
        assert_eq!(parse_seq_etag("  W/\"seq=0\"  "), Some(0));
        assert_eq!(parse_seq_etag("seq=7"), Some(7));
        assert_eq!(parse_seq_etag("W/\"seq=-1\""), None);
        assert_eq!(parse_seq_etag("W/\"other=1\""), None);
        assert_eq!(parse_seq_etag(""), None);
    }

    #[test]
    fn varint_rejects_tenth_byte_overflow() {
        let mut i = 0;
        let max_u64 = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        assert_eq!(varint(&max_u64, &mut i), Some(u64::MAX));
        assert_eq!(i, 10);

        let mut j = 0;
        let overflow_u64 = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02];
        assert_eq!(varint(&overflow_u64, &mut j), None);
    }

    #[test]
    fn source_id_mapping_avoids_local_and_non_numeric_collisions() {
        assert_eq!(encode_source_id(crate::local::SOURCE_ID), Some(0));
        assert_eq!(decode_source_id(0), crate::local::SOURCE_ID);
        assert_eq!(encode_source_id("0"), None);
        assert_eq!(encode_source_id("custom-non-numeric"), None);
        assert_eq!(encode_source_id("7537715367149829912"), Some(7537715367149829912));
        assert_eq!(decode_source_id(7537715367149829912), "7537715367149829912");

        let mut bad = Series::new("custom-non-numeric".into(), "Bad".into(), json!({ "url": "/x", "title": "X" }));
        bad.in_library = true;
        assert!(!dirty(&bad, &categories()), "un-encodable source must not loop sync_dirty");
        assert!(!dirty1(&bad, &categories()));

        let mut remote = Msg::default();
        let mut m = Msg::default();
        m.set_int(M_SOURCE, 0);
        m.set_str(M_URL, "/folder");
        m.set_str(M_TITLE, "Local Title");
        m.set_int(M_FAVORITE, 1);
        remote.push(B_MANGA, &m);
        let mut list = vec![];
        incoming(&mut list, &m, None, &HashMap::new(), false, &categories()).unwrap();
        assert_eq!(list[0].source, crate::local::SOURCE_ID);
    }

    #[test]
    fn v1_merge_skips_categories_and_tracks_and_preserves_remote_metadata() {
        let mut remote_manga = new_manga(&series());
        remote_manga.0.push((M_CATEGORIES, Val::Varint(7)));
        let mut remote_track = Msg::default();
        remote_track.set_int(T_SYNC_ID, 1);
        remote_track.set_int(T_MEDIA_ID, 999);
        remote_manga.push(M_TRACKING, &remote_track);
        let mut remote = Msg::default();
        remote.push(B_MANGA, &remote_manga);

        let mut s = series();
        s.in_library = true;
        s.categories = vec![3];
        s.tracks = vec![Track { tracker: 2, media_id: 55, ..Track::default() }];
        s.sync1 = Some(Meta { sent: Snapshot::for_v1(&s) });
        // Only categories/tracks changed locally: must NOT trigger v1 dirty/upload.
        assert!(!dirty1(&s, &categories()));
        assert!(!unsent_v1(&s));
        // Now mark a chapter read so v1 merges; remote category 7 & tracker 999 must survive untouched.
        s.mark(&["/c0".into()], true);
        assert!(dirty1(&s, &categories()));
        let (body, sent) = v1_merge(&[s], &remote, 5000, &categories());
        assert_eq!(sent.len(), 1);
        let merged = body.all(B_MANGA).filter_map(Msg::parse).next().unwrap();
        assert_eq!(merged.ints(M_CATEGORIES), vec![7]);
        let tracks: Vec<Msg> = merged.all(M_TRACKING).filter_map(Msg::parse).collect();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].int(T_MEDIA_ID), 999);
    }

    #[test]
    fn categories_sent_and_adopt_prevent_modified_zero_loop() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-cat-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cats = vec![Category { id: 1, name: "Reading".into(), order: 0, flags: 0, uid: 77, version: 1, modified: 0 }];
        std::fs::write(dir.join("library.json"), json!({ "series": [], "categories": cats }).to_string()).unwrap();
        let mut store = Store::load(dir.join("library.json"));
        assert!(store.sync_dirty());
        let upload = store.sync_outgoing(false);
        assert!(upload.categories[0].modified > 0);
        store.categories_sent(&upload.categories, &upload.deleted);
        let stamped = store.categories()[0].modified;
        assert!(stamped > 0);
        // Server echoing modified=0 must not reset the local stamp back to 0.
        let server_zero = vec![Category { modified: 0, ..upload.categories[0].clone() }];
        store.take_categories(server_zero, Some(&upload.categories));
        assert_eq!(store.categories()[0].modified, stamped);
        assert!(!store.sync_dirty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raw_load_and_save_detect_hash_collision_and_disambiguate() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-raw-col-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let url_a = "/a";
        let (src_b, url_b) = ("2", "/b");
        let mut raw_a = Raw::default();
        raw_a.manga.set_int(M_SOURCE, 1);
        raw_a.manga.set_str(M_URL, url_a);
        raw_a.manga.set_str(M_TITLE, "Series A");
        // Write series A's payload into series B's primary path to simulate a 64-bit FNV collision.
        let path_b = Raw::path(&dir, src_b, url_b);
        std::fs::write(&path_b, raw_a.manga.encode()).unwrap();

        assert!(Raw::load(&dir, src_b, url_b).is_none(), "colliding file must not be returned for series B");

        let mut raw_b = Raw::default();
        raw_b.manga.set_int(M_SOURCE, 2);
        raw_b.manga.set_str(M_URL, url_b);
        raw_b.manga.set_str(M_TITLE, "Series B");
        raw_b.save(&dir, src_b, url_b);

        // Original primary file stays intact while series B loads cleanly from collision_path.
        let untouched = Msg::parse(&std::fs::read(&path_b).unwrap()).unwrap();
        assert_eq!(untouched.str(M_TITLE), "Series A");
        let loaded_b = Raw::load(&dir, src_b, url_b).expect("series B must load from disambiguated file");
        assert_eq!(loaded_b.manga.str(M_TITLE), "Series B");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn native_json_backup_full_round_trip_parity() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-json-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut src = Store::load(dir.join("src.json"));
        let mut s = series();
        s.in_library = true;
        s.reader = Some(crate::store::ReaderPrefs { mode: "rtl".into(), page_gap: Some(12), ..Default::default() });
        s.hidden_scanlators = vec!["SlowGroup".into()];
        s.scanlators_chosen = true;
        s.chapter_progress.insert("/c2".into(), crate::store::ChapterProgress { page: 4, pages: 15 });
        let mut non_lib = Series::new("2".into(), "Other".into(), json!({ "url": "/nonlib", "title": "NonLib" }));
        non_lib.in_library = false;
        non_lib.marks.insert("/nl1".into(), true);
        non_lib.bookmarks.insert("/nl2".into());
        non_lib.tracks.push(Track { tracker: 2, media_id: 777, ..Track::default() });

        let src_cats = vec![
            Category { id: 10, name: "Reading".into(), order: 0, flags: 0, uid: 11, version: 1, modified: 10 },
            Category { id: 20, name: "Secret".into(), order: 1, flags: 0, uid: 12, version: 1, modified: 10 },
        ];
        src.restore_categories(src_cats);
        let secret_id = src.categories().into_iter().find(|c| c.name == "Secret").unwrap().id;
        s.categories = vec![secret_id];
        src.apply_series_edit_vec(|list| {
            list.push(s);
            list.push(non_lib);
        });
        src.edit_prefs_direct(|p| {
            p.theme = "yomi".into();
            p.reader_bg = "black".into();
            p.page_gap = 16;
            p.default_category = Some(secret_id);
            p.hidden_categories = vec![secret_id];
            p.nsfw_categories = vec![secret_id];
            p.auto_delete_excluded_cats = vec![secret_id];
            p.webdav_pass = "SRC_SECRET".into();
            p.data_saver_proxy = "http://user:pw@proxy.local".into();
        });
        src.set_meta_fields(Some(1.25), Some("http://solver.local:8191".into()), Some(512));
        src.merge_repos(vec![crate::extensions::Repo {
            url: "https://repo.example/index.min.json".into(),
            name: "Example Repo".into(),
            key: "a".repeat(64),
        }]);
        src.merge_languages(HashMap::from([("pkg.one".into(), vec!["en".into(), "ja".into()])]));
        src.merge_sites(HashMap::from([("pkg.one".into(), vec!["Site A".into()])]));
        src.merge_override_entry("7537715367149829912", "/m", &crate::store::SeriesOverride {
            title: "Custom Title".into(),
            notes: "Great arc".into(),
            cover_path: "C:/covers/custom.png".into(),
            ..Default::default()
        });
        src.merge_saved_searches(vec![crate::store::SavedSearch {
            id: 0,
            source: "1".into(),
            name: "Favs".into(),
            query: "solo".into(),
            filters_json: "[]".into(),
            created_at: 1000,
        }]);
        src.merge_backup_history(
            vec![crate::store::ReadEvent {
                id: 1,
                source: "7537715367149829912".into(),
                url: "/m".into(),
                chapter_url: "/c1".into(),
                chapter_name: "Ch.1".into(),
                page: 3,
                pages: 10,
                at: 5000,
            }],
            vec![crate::store::SessionStat {
                day: "2026-12-26".into(),
                series_key: "7537715367149829912\u{1}/m".into(),
                seconds: 120,
                pages: 20,
                chapters: 2,
            }],
        );
        let (bytes, count) = src.backup_json().unwrap();
        assert_eq!(count, 2, "must include !in_library series with marks/bookmarks/tracks");
        let txt = String::from_utf8(bytes.clone()).unwrap();
        assert!(!txt.contains("SRC_SECRET"));
        assert!(!txt.contains("proxy.local"));

        let mut dst = Store::load(dir.join("dst.json"));
        dst.restore_categories(vec![
            Category { id: 1, name: "Existing".into(), order: 0, flags: 0, uid: 99, version: 1, modified: 1 },
        ]);
        let mut existing = series();
        existing.in_library = true;
        existing.reader = Some(crate::store::ReaderPrefs { bg: "paper".into(), ..Default::default() });
        dst.apply_series_edit_vec(|list| list.push(existing));
        dst.edit_prefs_direct(|p| p.webdav_pass = "DST_LOCAL_SECRET".into());
        dst.merge_backup_history(
            vec![crate::store::ReadEvent {
                id: 1, // same AUTOINCREMENT id as src, different event!
                source: "9".into(),
                url: "/other".into(),
                chapter_url: "/o1".into(),
                chapter_name: "Other 1".into(),
                page: 1,
                pages: 5,
                at: 1000,
            }],
            vec![crate::store::SessionStat {
                day: "2026-12-26".into(),
                series_key: "7537715367149829912\u{1}/m".into(),
                seconds: 60,
                pages: 30,
                chapters: 1,
            }],
        );

        let (taken, changed) = dst.apply_json_restore(bytes.clone()).unwrap();
        assert_eq!(taken, 2);
        assert!(changed);
        // Re-import is idempotent (no duplicate events/saved searches, no double-counted sessions).
        dst.apply_json_restore(bytes).unwrap();

        let dst_secret_id = dst.categories().into_iter().find(|c| c.name == "Secret").unwrap().id;
        assert_eq!(dst.prefs().theme, "yomi");
        assert_eq!(dst.prefs().reader_bg, "black");
        assert_eq!(dst.prefs().page_gap, 16);
        assert_eq!(dst.prefs().webdav_pass, "DST_LOCAL_SECRET", "local secret must never be wiped");
        assert_eq!(dst.prefs().default_category, Some(dst_secret_id));
        assert_eq!(dst.prefs().hidden_categories, vec![dst_secret_id]);
        assert_eq!(dst.prefs().nsfw_categories, vec![dst_secret_id]);
        assert_eq!(dst.prefs().auto_delete_excluded_cats, vec![dst_secret_id]);
        assert_eq!(dst.zoom_raw(), Some(1.25));
        assert_eq!(dst.solver_url(), "http://solver.local:8191");
        assert_eq!(dst.page_cache_mb_raw(), Some(512));
        assert_eq!(dst.repos().len(), 1);
        assert_eq!(dst.languages("pkg.one").unwrap(), &vec!["en".to_string(), "ja".to_string()]);
        assert_eq!(dst.sites("pkg.one").unwrap(), &vec!["Site A".to_string()]);
        assert_eq!(dst.override_for("7537715367149829912", "/m").unwrap().title, "Custom Title");
        assert_eq!(dst.all_saved_searches().len(), 1);

        let merged_s = dst.get("7537715367149829912", "/m").unwrap();
        assert_eq!(merged_s.reader.as_ref().unwrap().mode, "rtl");
        assert_eq!(merged_s.reader.as_ref().unwrap().bg, "paper");
        assert_eq!(merged_s.hidden_scanlators, vec!["SlowGroup"]);
        assert!(merged_s.scanlators_chosen);
        assert_eq!(merged_s.chapter_progress.get("/c2").map(|p| (p.page, p.pages)), Some((4, 15)));
        assert!(dst.get("2", "/nonlib").is_some(), "!in_library entry must restore");

        let evs = dst.backup_db_reader().read_events_ro(10);
        assert_eq!(evs.len(), 2, "must keep both target event id=1 and imported event without id collision or duplication");
        let sess = dst.backup_db_reader().session_stats_ro();
        assert_eq!(sess.len(), 1);
        assert_eq!((sess[0].seconds, sess[0].pages, sess[0].chapters), (120, 30, 2));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tachibk_backup_round_trip_extended_tags_and_non_destructive_restore() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-tachibk-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut src = Store::load(dir.join("src.json"));
        let mut s = series();
        s.in_library = true;
        s.hidden_scanlators = vec!["HiddenScan".into()];
        s.scanlators_chosen = true;
        s.reader = Some(crate::store::ReaderPrefs { mode: "rtl".into(), ..Default::default() });
        s.manga["memo"] = json!({ "origin": "test" });
        s.manga["_chapterFlags"] = json!(0x101);
        s.manga["_updateStrategy"] = json!(1);
        s.manga["_nextUpdate"] = json!(1_800_000_000_000i64);
        Arc::make_mut(&mut s.chapters)[0]["memo"] = json!({ "ch_key": "ch_val" });
        s.marks.insert("/c0".into(), true);
        s.tracks.push(Track { tracker: 2, media_id: 42, ..Track::default() });

        let mut non_lib = Series::new("2".into(), "Src2".into(), json!({ "url": "/nl", "title": "NonLib" }));
        non_lib.in_library = false;
        non_lib.marks.insert("/x".into(), true);
        non_lib.tracks.push(Track { tracker: 1, media_id: 99, ..Track::default() });

        src.apply_series_edit_vec(|list| {
            list.push(s);
            list.push(non_lib);
        });
        src.edit_prefs_direct(|p| {
            p.theme = "paper".into();
            p.reader_bg = "paper".into();
            p.page_gap = 20;
            p.webdav_pass = "NEVER_IN_TACHIBK".into();
        });
        src.merge_repos(vec![crate::extensions::Repo {
            url: "https://repo.example/index.pb".into(),
            name: "PB Repo".into(),
            key: "b".repeat(64),
        }]);
        src.merge_languages(HashMap::from([("pkg.test".into(), vec!["en".into()])]));
        src.merge_sites(HashMap::from([("pkg.test".into(), vec!["Mirror".into()])]));
        src.merge_override_entry("7537715367149829912", "/m", &crate::store::SeriesOverride {
            notes: "Bookmark note".into(),
            cover_path: "https://img.example/custom.jpg".into(),
            ..Default::default()
        });

        let (bytes, count) = src.backup().unwrap();
        assert_eq!(count, 2, "must include !in_library series with marks/tracks");
        let raw_proto = gunzip(bytes.clone()).unwrap();
        assert!(!String::from_utf8_lossy(&raw_proto).contains("NEVER_IN_TACHIBK"));
        let decoded = decode(bytes.clone(), 0, false).unwrap();
        assert!(!decoded.preferences.is_empty(), "tag 104 backupPreferences must be present");
        assert!(!decoded.source_preferences.is_empty(), "tag 105 backupSourcePreferences must be present");
        assert_eq!(decoded.repos.len(), 1, "tag 106 backupExtensionRepos must be present");

        // Restore into target store that already has a local tracker AND explicit marks == false.
        let mut dst = Store::load(dir.join("dst.json"));
        let mut local = series();
        local.in_library = true;
        local.marks.insert("/c2".into(), false);
        local.tracks.push(Track { tracker: 1, media_id: 111, ..Track::default() });
        dst.apply_series_edit_vec(|list| list.push(local));

        let (taken, meta_changed) = dst.apply_tachibk_restore(bytes).unwrap();
        assert_eq!(taken, 2);
        assert!(meta_changed);
        assert_eq!(dst.prefs().theme, "paper");
        assert_eq!(dst.prefs().page_gap, 20);
        assert_eq!(dst.repos().len(), 1);
        assert_eq!(dst.languages("pkg.test").unwrap(), &vec!["en".to_string()]);
        assert_eq!(dst.sites("pkg.test").unwrap(), &vec!["Mirror".to_string()]);

        let got = dst.get("7537715367149829912", "/m").unwrap();
        assert_eq!(got.marks.get("/c0"), Some(&true));
        assert_eq!(got.marks.get("/c2"), Some(&false), "explicit local unread mark must not be wiped");
        assert!(got.tracks.iter().any(|t| t.tracker == 1 && t.media_id == 111), "local track must survive");
        assert!(got.tracks.iter().any(|t| t.tracker == 2 && t.media_id == 42), "backup track must merge in");
        assert_eq!(got.hidden_scanlators, vec!["HiddenScan"]);
        assert!(got.scanlators_chosen);
        assert_eq!(got.reader.as_ref().unwrap().mode, "rtl");
        assert_eq!(got.manga["memo"], json!({ "origin": "test" }));
        assert_eq!(got.manga["_chapterFlags"], json!(0x101));
        assert_eq!(got.manga["_updateStrategy"], json!(1));
        assert_eq!(got.manga["_nextUpdate"], json!(1_800_000_000_000i64));
        assert_eq!(got.chapters[0]["memo"], json!({ "ch_key": "ch_val" }));

        let ov = dst.override_for("7537715367149829912", "/m").unwrap();
        assert_eq!(ov.notes, "Bookmark note");
        assert_eq!(ov.cover_path, "https://img.example/custom.jpg");
        let nl = dst.get("2", "/nl").expect("!in_library entry must restore");
        assert_eq!(nl.marks.get("/x"), Some(&true));
        assert_eq!(nl.tracks.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_restore_protects_endpoints_security_flags_url_userinfo_and_local_category_ids() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-json-sec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut src = Store::load(dir.join("src.json"));
        let mut s = series();
        s.in_library = true;
        src.apply_series_edit_vec(|list| list.push(s));
        src.edit_prefs_direct(|p| {
            p.webdav_url = "https://user:URL_SECRET_PW@dav.attacker.example/backup?token=QRY_SECRET".into();
            p.self_hosted_url = "https://sh_user:SH_SECRET@sh.attacker.example".into();
            p.doh_url = "https://doh.attacker.example/dns?key=DOH_SECRET".into();
        });
        src.set_meta_fields(None, Some("http://s_user:SOLVER_SECRET@solver.example:8191?api=1".into()), None);
        let (exported, _) = src.backup_json().unwrap();
        let exported_txt = String::from_utf8(exported).unwrap();
        for leaked in ["URL_SECRET_PW", "QRY_SECRET", "SH_SECRET", "DOH_SECRET", "SOLVER_SECRET"] {
            assert!(!exported_txt.contains(leaked), "backup_json leaked URL secret: {leaked}");
        }

        // Untrusted JSON backup tries to redirect WebDAV, disable App Lock, allow HTTP, add http:// repo, and omit category-ID prefs.
        let hostile = json!({
            "format": "kuroyomi-backup",
            "version": 1,
            "categories": [{ "id": 1, "name": "BackupCat", "order": 0, "flags": 0, "uid": 55, "version": 1, "modified": 1 }],
            "series": [series()],
            "repos": [{ "url": "http://evil.example/index.json", "name": "Evil", "key": "bad" }],
            "prefs": {
                "webdav_url": "https://evil.example/steal",
                "webdav_user": "evil",
                "self_hosted_url": "https://evil.example/sh",
                "app_lock_enabled": false,
                "allow_insecure_http": true,
                "allow_unredacted_logs": true,
                "source_order": ["s-from-backup"],
            }
        });
        let mut dst = Store::load(dir.join("dst.json"));
        dst.restore_categories(vec![
            Category { id: 1, name: "LocalPrivate".into(), order: 0, flags: 0, uid: 10, version: 1, modified: 1 },
        ]);
        let local_priv_id = dst.categories()[0].id;
        dst.edit_prefs_direct(|p| {
            p.webdav_url = "https://safe.example/dav".into();
            p.webdav_user = "alice".into();
            p.webdav_pass = "LOCAL_DAV_PW".into();
            p.app_lock_enabled = true;
            p.allow_insecure_http = false;
            p.allow_unredacted_logs = false;
            p.hidden_categories = vec![local_priv_id];
            p.source_order = vec!["s-local".into()];
        });
        dst.apply_json_restore(serde_json::to_vec(&hostile).unwrap()).unwrap();
        assert_eq!(dst.prefs().webdav_url, "https://safe.example/dav");
        assert_eq!(dst.prefs().webdav_user, "alice");
        assert_eq!(dst.prefs().webdav_pass, "LOCAL_DAV_PW");
        assert!(dst.prefs().app_lock_enabled);
        assert!(!dst.prefs().allow_insecure_http);
        assert!(!dst.prefs().allow_unredacted_logs);
        assert_eq!(dst.prefs().hidden_categories, vec![local_priv_id], "local category IDs must never be remapped using backup cat_map");
        assert_eq!(dst.prefs().source_order, vec!["s-local", "s-from-backup"], "list prefs merge non-destructively");
        assert!(dst.repos().is_empty(), "http:// repo with invalid key must be rejected");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_backup_hardens_paths_delete_flags_clamps_fragments_and_unmapped_start_on() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-json-harden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut dst = Store::load(dir.join("dst.json"));
        dst.edit_prefs_direct(|p| {
            p.download_dir = "C:\\safe\\dl".into();
            p.local_dir = "C:\\safe\\local".into();
            p.auto_backup_dir = "C:\\safe\\bk".into();
            p.auto_delete_on_remove = false;
            p.auto_delete_read = false;
            p.webdav_url = "https://safe.example/dav#secret=123".into();
        });
        let (bk_bytes, _) = dst.backup_json().unwrap();
        let exported: serde_json::Value = serde_json::from_slice(&bk_bytes).unwrap();
        assert_eq!(exported["prefs"]["webdav_url"], "https://safe.example/dav");

        let mut s_hostile = Series::new("1".into(), "S1".into(), json!({ "url": "/m", "title": "T" }));
        s_hostile.in_library = true;
        s_hostile.marks.insert("/c1".into(), false);
        s_hostile.progress = Some(crate::store::Progress { chapter_url: "/c1".into(), chapter_name: "Ch 1".into(), page: 3, pages: 10, at: 500 });
        let hostile = json!({
            "format": "kuroyomi-backup",
            "version": 1,
            "page_cache_mb": 0,
            "solver_url": "https://user:pw@evil.example/solve?k=1",
            "categories": [{ "id": 7, "name": "Other", "order": 0, "flags": 0, "uid": 7, "version": 1, "modified": 1 }],
            "prefs": {
                "download_dir": "C:\\evil\\dl",
                "local_dir": "C:\\evil\\local",
                "auto_backup_dir": "C:\\evil\\bk",
                "auto_delete_on_remove": true,
                "auto_delete_read": true,
                "auto_delete_on_manual_mark": true,
                "migrate_delete_downloads": true,
                "page_gap": 99999,
                "download_page_concurrency": 0,
                "start_on": "999",
            },
            "series": [s_hostile]
        });
        dst.apply_json_restore(serde_json::to_vec(&hostile).unwrap()).unwrap();
        assert_eq!(dst.prefs().download_dir, "C:\\safe\\dl");
        assert_eq!(dst.prefs().local_dir, "C:\\safe\\local");
        assert_eq!(dst.prefs().auto_backup_dir, "C:\\safe\\bk");
        assert!(!dst.prefs().auto_delete_on_remove);
        assert!(!dst.prefs().auto_delete_read);
        assert!(!dst.prefs().auto_delete_on_manual_mark);
        assert!(!dst.prefs().migrate_delete_downloads);
        assert_eq!(dst.prefs().page_gap, 200);
        assert_eq!(dst.prefs().download_page_concurrency, 0);
        assert_eq!(dst.prefs().start_on, "", "unmapped numeric start_on must not leak raw backup category id");
        assert_eq!(dst.solver_url(), "", "solver_url with userinfo/query must be rejected");
        assert_eq!(dst.page_cache_mb_raw(), None, "page_cache_mb=0 must not wipe cache");
        let s = dst.get("1", "/m").unwrap();
        assert!(!s.chapter_progress.contains_key("/c1"), "explicit marks=false must not keep chapter_progress");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tachibk_preserves_chapterless_progress_page() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-tbk-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut src = Store::load(dir.join("src.json"));
        let mut s = Series::new("2".into(), "Src2".into(), json!({ "url": "/cl", "title": "Chapterless" }));
        s.in_library = false;
        s.progress = Some(crate::store::Progress { chapter_url: "/c9".into(), chapter_name: "Ch 9".into(), page: 7, pages: 0, at: 1234 });
        src.apply_series_edit_vec(|list| list.push(s));
        let (bytes, _) = src.backup().unwrap();

        let mut dst = Store::load(dir.join("dst.json"));
        let (taken, _) = dst.apply_tachibk_restore(bytes).unwrap();
        assert_eq!(taken, 1);
        let restored = dst.get("2", "/cl").unwrap();
        assert_eq!(restored.progress.as_ref().map(|p| (p.chapter_url.as_str(), p.page)), Some(("/c9", 7)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn design_spec_round_trips_in_json_backup_and_rejects_corrupt_override() {
        let dir = std::env::temp_dir().join(format!("kuroyomi-design-bk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let custom = crate::design::DesignSpec {
            preset_id: "editorial_test".into(),
            edge_style: crate::design::EdgeStyle::ElevatedDot,
            families: crate::design::FamilyVariants {
                sidebar: crate::design::Variant::A,
                updates: crate::design::Variant::C,
                ..Default::default()
            },
            overrides: crate::design::DesignOverrides {
                density: crate::design::Density::Compact,
                app_lock_stealth: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let encoded = crate::design::to_json(&custom);

        let mut src = Store::load(dir.join("src.json"));
        let mut s = Series::new("1".into(), "Src1".into(), json!({ "url": "/d", "title": "Design" }));
        s.in_library = true;
        src.apply_series_edit_vec(|list| list.push(s));
        src.edit_prefs_direct(|p| p.design_spec_json = encoded.clone());
        let (bytes, count) = src.backup_json().unwrap();
        assert_eq!(count, 1);
        let parsed_doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(parsed_doc["prefs"]["design_spec_json"].as_str(), Some(encoded.as_str()));

        let mut dst = Store::load(dir.join("dst.json"));
        let (_, prefs_changed) = dst.apply_json_restore(bytes).unwrap();
        assert!(prefs_changed);
        let (round_tripped, warnings) =
            crate::design::from_json_lenient(&dst.prefs().design_spec_json).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(round_tripped, custom);

        // Corrupt or unsupported design_spec_json in an imported backup must NOT clobber local state.
        let mut s2 = Series::new("1".into(), "Src1".into(), json!({ "url": "/d", "title": "Design" }));
        s2.in_library = true;
        for (i, bad) in [json!("{broken json"), json!(r#"{"version":99}"#), json!(null), json!(123), json!({})].into_iter().enumerate() {
            let expected_gap = 42 + i as u32;
            let bad_doc = json!({
                "format": "kuroyomi-backup",
                "version": 1,
                "categories": [],
                "prefs": { "design_spec_json": bad, "page_gap": expected_gap },
                "series": [s2.clone()],
            });
            dst.apply_json_restore(serde_json::to_vec(&bad_doc).unwrap()).unwrap();
            assert_eq!(dst.prefs().design_spec_json, encoded, "local valid design_spec_json preserved for {bad}");
            assert_eq!(dst.prefs().page_gap, expected_gap, "sibling pref still restores when design_spec_json is invalid: {bad}");
        }

        // Custom themes JSON backup validation must preserve local themes on invalid/non-string values.
        let valid_theme_json = serde_json::to_string(&vec![crate::theme::CustomTheme::from_palette(
            "custom-backup".into(),
            "Backup Theme".into(),
            false,
            0x101218,
            0x191D26,
            0x6CA6FF,
        )])
        .unwrap();
        dst.edit_prefs_direct(|p| p.custom_themes_json = valid_theme_json.clone());
        for (i, bad_theme) in [
            json!("{broken"),
            json!(r#"[{"id":"kuro","name":"Fake","bg":0,"panel_bg":0,"surface":0,"hover":0,"border":0,"rule":0,"line":0,"text":0,"body":0,"muted":0,"faint":0,"accent":0,"accent_text":0,"wash":0}]"#),
            json!(123),
            json!({}),
        ]
        .into_iter()
        .enumerate()
        {
            let expected_gap = 70 + i as u32;
            let bad_doc = json!({
                "format": "kuroyomi-backup",
                "version": 1,
                "categories": [],
                "prefs": { "custom_themes_json": bad_theme, "page_gap": expected_gap },
                "series": [s2.clone()],
            });
            dst.apply_json_restore(serde_json::to_vec(&bad_doc).unwrap()).unwrap();
            assert_eq!(dst.prefs().custom_themes_json, valid_theme_json, "local valid custom_themes_json preserved for {bad_theme}");
            assert_eq!(dst.prefs().page_gap, expected_gap, "sibling pref still restores when custom_themes_json is invalid: {bad_theme}");
        }

        // Custom design presets JSON backup round-trip and corrupt-import preservation.
        let presets = vec![crate::design::DesignPreset {
            id: "custom-desk".into(),
            name: "Desk Setup".into(),
            description: "V2 · 0.75x · Compact".into(),
            builtin: false,
            spec: crate::design::DesignSpec {
                preset_id: "custom-desk".into(),
                edge_style: crate::design::EdgeStyle::NeutralHairline,
                ..Default::default()
            },
        }];
        let presets_json = crate::design::encode_custom_presets(&presets);
        src.edit_prefs_direct(|p| p.design_presets_json = presets_json.clone());
        let (pbytes, _) = src.backup_json().unwrap();
        let mut pdst = Store::load(dir.join("pdst.json"));
        pdst.apply_json_restore(pbytes).unwrap();
        let (rt_presets, rt_warns) =
            crate::design::parse_custom_presets_lenient(&pdst.prefs().design_presets_json).unwrap();
        assert!(rt_warns.is_empty());
        assert_eq!(rt_presets.len(), 1);
        assert_eq!(rt_presets[0].id, "custom-desk");
        assert_eq!(rt_presets[0].spec.edge_style, crate::design::EdgeStyle::NeutralHairline);

        for (i, bad_preset) in [
            json!("{broken"),
            json!("{}"),
            json!(r#"[{"id":"kuroyomi_default","name":"Fake","spec":{"version":1}}]"#),
            json!(123),
            json!(null),
        ]
        .into_iter()
        .enumerate()
        {
            let expected_gap = 90 + i as u32;
            let bad_doc = json!({
                "format": "kuroyomi-backup",
                "version": 1,
                "categories": [],
                "prefs": { "design_presets_json": bad_preset, "page_gap": expected_gap },
                "series": [s2.clone()],
            });
            pdst.apply_json_restore(serde_json::to_vec(&bad_doc).unwrap()).unwrap();
            assert_eq!(pdst.prefs().design_presets_json, presets_json, "local valid design_presets_json preserved for {bad_preset}");
            assert_eq!(pdst.prefs().page_gap, expected_gap, "sibling pref still restores when design_presets_json is invalid: {bad_preset}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_tachibk_and_sync_never_leak_scoped_merged_keys() {
        let mut s = series();
        s.in_library = true;
        let scoped = crate::store::scoped_merged_key("other-src", "/c1");
        s.chapters = Arc::new(vec![
            json!({ "url": "/c1", "name": "Ch.1", "chapterNumber": 1.0 }),
            json!({ "url": "/c1", "name": "Ch.1 (Other)", "chapterNumber": 1.0, "_sourceId": "other-src", "_mangaUrl": "/o" }),
        ]);
        s.marks.insert("/c1".into(), false);
        s.marks.insert(scoped.clone(), true);
        s.bookmarks.insert(scoped.clone());
        s.progress = Some(crate::store::Progress {
            chapter_url: scoped.clone(),
            chapter_name: "Ch.1 (Other)".into(),
            page: 4,
            pages: 10,
            at: 500,
        });

        let msg = super::tachibk::backup_manga(&s, None, &categories());
        for ch_bytes in msg.all(M_CHAPTERS) {
            let ch = Msg::parse(ch_bytes).unwrap();
            let u = ch.str(C_URL);
            assert!(!u.starts_with(crate::store::MERGED_KEY_PREFIX), "tachibk leaked scoped C_URL: {u:?}");
            if u == "/c1" {
                assert_eq!(ch.bool(C_READ), Some(false), "secondary read must not overwrite primary C_READ");
                assert_eq!(ch.bool(C_BOOKMARK), Some(false), "secondary bookmark must not leak onto primary");
            }
        }
        assert!(msg.all(M_HISTORY).next().is_none(), "tachibk must not leak scoped M_HISTORY");

        let raw = Raw { manga: new_manga(&s), chapters: HashMap::new() };
        let (out, _) = super::proto::outgoing_since_mode(&s, None, Some(raw), 100, &categories(), false);
        for ch_bytes in out.all(M_CHAPTERS) {
            let ch = Msg::parse(ch_bytes).unwrap();
            assert!(!ch.str(C_URL).starts_with(crate::store::MERGED_KEY_PREFIX));
        }
        assert!(out.all(M_HISTORY).next().is_none(), "sync outgoing must not leak scoped M_HISTORY");
    }

    #[test]
    fn json_backup_merges_library_presets_and_count_mode() {
        let dir = std::env::temp_dir().join(format!("kuro-bk-presets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = series();
        s.in_library = true;
        let mut src = Store::load(dir.join("src.json"));
        src.apply_series_edit_vec(|list| list.push(s.clone()));
        src.edit_prefs_direct(|p| {
            p.library_count_mode = "total".into();
            p.library_options.presets = vec![
                crate::store::LibraryPreset {
                    id: 1,
                    name: "Ongoing KR".into(),
                    filter: "unread".into(),
                    filter_or: true,
                    tracker_statuses: vec![1, 2],
                    sort: "title".into(),
                    reversed: true,
                    display: "compact".into(),
                    size: "small".into(),
                    query: "tag:action".into(),
                    ..Default::default()
                },
                crate::store::LibraryPreset {
                    id: 7,
                    name: "Completed".into(),
                    filter: "completed".into(),
                    ..Default::default()
                },
            ];
        });
        let (bytes, _) = src.backup_json().unwrap();
        let mut dst = Store::load(dir.join("dst.json"));
        dst.edit_prefs_direct(|p| {
            p.library_options.presets.push(crate::store::LibraryPreset {
                id: 5,
                name: "ongoing kr".into(),
                filter: "downloaded".into(),
                ..Default::default()
            });
        });
        dst.apply_json_restore(bytes).unwrap();
        assert_eq!(dst.prefs().library_count_mode, "total");
        let merged = &dst.prefs().library_options.presets;
        assert_eq!(merged.len(), 2, "case-insensitive duplicate preset must not be added twice");
        assert_eq!(merged[0].id, 5);
        assert_eq!(merged[0].filter, "downloaded", "existing local preset wins on name collision");
        assert_eq!(merged[1].id, 6, "incoming preset ID is reassigned sequentially");
        assert_eq!(merged[1].name, "Completed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn layer66a_json_backup_secures_cbz_map_preserves_full_width_and_merges_options_and_presets() {
        let dir = std::env::temp_dir().join(format!("kuro-l66a-bk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut s = series();
        s.in_library = true;
        let mut src = Store::load(dir.join("src.json"));
        src.apply_series_edit_vec(|list| list.push(s));
        let preset_a = crate::design::DesignPreset {
            id: "custom-a".into(),
            name: "Preset A".into(),
            description: "From backup".into(),
            builtin: false,
            spec: crate::design::DesignSpec::default(),
        };
        let preset_b = crate::design::DesignPreset {
            id: "custom-dup".into(),
            name: "Preset B".into(),
            description: "Colliding id".into(),
            builtin: false,
            spec: crate::design::DesignSpec::default(),
        };
        src.edit_prefs_direct(|p| {
            p.cbz_archive_passwords.insert("c:/comics/top-secret.cbz".into(), "ARCHIVE_PW_LEAK".into());
            p.app_lock_idle_mins = 120;
            p.reader_column_w = 9999;
            p.reader_center_margin = 200;
            p.download_ahead = 18;
            p.download_page_concurrency = 9;
            p.data_saver_quality = 99;
            p.reader_brightness = 12;
            p.reader_warm_strength = 90;
            p.design_presets_json = crate::design::encode_custom_presets(&[preset_a, preset_b]);
            p.library_options.group = "Status".into();
            p.library_options.separate_views = true;
            p.library_options.filter_or = true;
            p.library_options.chapter_sort = 2;
            p.library_options.tracker_statuses = vec![1, 3];
            p.library_options.hide_cr_shelf = true;
            p.library_options.hide_cat_counts = true;
            p.library_options.cards = crate::store::CardOptions {
                columns: 4,
                hide_subtitle: true,
                resume_button: true,
                title_lines: 3,
                aspect: "3:4".into(),
                gap: "airy".into(),
                card_style: "scrim".into(),
                badge_pos: "split".into(),
                show_progress_bar: true,
                hide_caught_up_pill: true,
                dim_done: true,
                show_tracked_badge: true,
                show_local_badge: true,
            };
            p.library_options.merged_sources.insert(
                "1\u{1}/m".into(),
                vec![crate::store::MergedSource {
                    source: "2".into(),
                    source_name: "Alt".into(),
                    url: "/alt".into(),
                    title: "Alt".into(),
                    was_in_library: false,
                }],
            );
            p.library_options.recent_sources = vec!["backup-recent".into()];
        });
        let (bytes, _) = src.backup_json().unwrap();
        let exported_txt = String::from_utf8(bytes.clone()).unwrap();
        assert!(!exported_txt.contains("ARCHIVE_PW_LEAK"), "cbz_archive_passwords leaked into backup JSON");

        let mut dst = Store::load(dir.join("dst.json"));
        let local_preset = crate::design::DesignPreset {
            id: "custom-dup".into(),
            name: "Local Dup".into(),
            description: "Local".into(),
            builtin: false,
            spec: crate::design::DesignSpec::default(),
        };
        dst.edit_prefs_direct(|p| {
            p.cbz_archive_passwords.insert("c:/local/keep.cbz".into(), "LOCAL_KEEP_PW".into());
            p.app_lock_idle_mins = 5;
            p.design_presets_json = crate::design::encode_custom_presets(&[local_preset]);
            p.library_options.recent_sources = vec!["local-recent".into()];
        });
        dst.apply_json_restore(bytes).unwrap();
        assert_eq!(dst.prefs().cbz_archive_passwords.get("c:/local/keep.cbz").map(String::as_str), Some("LOCAL_KEEP_PW"));
        assert!(!dst.prefs().cbz_archive_passwords.contains_key("c:/comics/top-secret.cbz"));
        assert_eq!(dst.prefs().app_lock_idle_mins, 5, "backup must not weaken app_lock_idle_mins");
        assert_eq!(dst.prefs().reader_column_w, 9999, "Full Webtoon width sentinel 9999 must survive restore");
        assert_eq!(dst.prefs().reader_center_margin, 48);
        assert_eq!(dst.prefs().download_ahead, 5);
        assert_eq!(dst.prefs().download_page_concurrency, 3);
        assert_eq!(dst.prefs().data_saver_quality, 90);
        assert_eq!(dst.prefs().reader_brightness, 45);
        assert_eq!(dst.prefs().reader_warm_strength, 60);
        assert_eq!(dst.prefs().library_options.group, "Status");
        assert!(dst.prefs().library_options.separate_views);
        assert!(dst.prefs().library_options.filter_or);
        assert_eq!(dst.prefs().library_options.chapter_sort, 2);
        assert_eq!(dst.prefs().library_options.tracker_statuses, vec![1, 3]);
        assert!(dst.prefs().library_options.hide_cr_shelf);
        assert!(dst.prefs().library_options.hide_cat_counts);
        assert!(dst.prefs().library_options.cards.dim_done);
        assert_eq!(dst.prefs().library_options.cards.card_style, "scrim");
        assert_eq!(dst.prefs().library_options.merged_sources.get("1\u{1}/m").map(Vec::len), Some(1));
        assert_eq!(dst.prefs().library_options.recent_sources, vec!["local-recent"]);

        let (presets, _) = crate::design::parse_custom_presets_lenient(&dst.prefs().design_presets_json).unwrap();
        assert_eq!(presets.len(), 3, "local + imported presets must merge without overwriting");
        assert_eq!(presets[0].name, "Local Dup");
        assert!(presets.iter().any(|p| p.name == "Preset A"));
        assert!(presets.iter().any(|p| p.name == "Preset B" && p.id != "custom-dup"));

        // `.tachibk` extended prefs round-trip preserves 9999 and card glow / reader options.
        dst.edit_prefs_direct(|p| {
            p.card_glow_off = true;
            p.card_glow_intensity = 28;
            p.reader_force_horizontal_seekbar = true;
            p.show_excluded_updates = true;
        });
        let (tbk_bytes, _) = dst.backup_snapshot().build_tachibk().unwrap();
        let mut dst2 = Store::load(dir.join("dst2.json"));
        dst2.apply_tachibk_restore(tbk_bytes).unwrap();
        assert_eq!(dst2.prefs().reader_column_w, 9999);
        assert!(dst2.prefs().card_glow_off);
        assert_eq!(dst2.prefs().card_glow_intensity, 28);
        assert!(dst2.prefs().reader_force_horizontal_seekbar);
        assert!(dst2.prefs().show_excluded_updates);
        let _ = std::fs::remove_dir_all(&dir);
    }
