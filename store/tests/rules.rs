//! Who may do what, who is told, and when.

use board_store::boards::{self, Role};
use board_store::cards::{self, Find};
use board_store::{Error, Me, Store, notices, people, reminders};
use chrono::NaiveDateTime;
use serde_json::json;

struct Office {
    s: Store,
    dir: std::path::PathBuf,
    owner: Me,
    aisyah: Me,
    ben: Me,
    outsider: Me,
    board: i64,
    list: i64,
    done: i64,
}

impl Drop for Office {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn office(name: &str) -> Office {
    let dir = std::env::temp_dir().join(format!("staff-board-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Store::open(&dir).unwrap();
    let person = |username: &str, owner: bool| {
        let id = s.change(|tx| people::add(tx, username, username, "hash", owner, false)).unwrap();
        s.change(|tx| notices::add_device(tx, id, "android", "phone", &format!("phone-{username}"), None)).unwrap();
        s.read(|c| people::by_id(c, id)).unwrap().me()
    };
    let (owner, aisyah, ben, outsider) = (person("owner", true), person("aisyah", false), person("ben", false), person("casey", false));
    let board = s.change(|tx| boards::create(tx, &owner, "Site work", "rust", false, &["To do", "Done"])).unwrap();
    s.change(|tx| boards::set_person(tx, &owner, board, aisyah.id, Some("member"))).unwrap();
    s.change(|tx| boards::set_person(tx, &owner, board, ben.id, Some("viewer"))).unwrap();
    let lists = s.read(|c| boards::lists(c, board, false)).unwrap();
    let (list, done) = (lists[0]["id"].as_i64().unwrap(), lists[1]["id"].as_i64().unwrap());
    for p in [&aisyah, &ben] {
        s.change(|tx| notices::read(tx, p.id, None, Some(i64::MAX))).unwrap();
    }
    Office { s, dir, owner, aisyah, ben, outsider, board, list, done }
}

fn kinds(o: &Office, who: &Me) -> Vec<String> {
    let all = o.s.read(|c| notices::list(c, who.id, None, 50)).unwrap();
    all["notices"].as_array().unwrap().iter().filter(|n| n["read"] == false).map(|n| n["kind"].as_str().unwrap().to_string()).collect()
}

fn at(t: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M").unwrap()
}

#[test]
fn who_isnt_on_a_board_sees_nothing_of_it_and_a_viewer_changes_nothing() {
    let o = office("access");
    let card = o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, "Secret plan", &json!({}))).unwrap();
    assert!(matches!(o.s.read(|c| boards::full(c, &o.outsider, o.board, false)), Err(Error::Gone)));
    assert!(matches!(o.s.read(|c| cards::full(c, &o.outsider, card)), Err(Error::Gone)));
    assert!(matches!(o.s.change(|tx| cards::comment(tx, &o.outsider, card, "hi")), Err(Error::Gone)));
    let find = |me: &Me| o.s.read(|c| cards::find(c, me, &Find { words: "secret".into(), most: 10, ..Default::default() })).unwrap().len();
    assert_eq!((find(&o.outsider), find(&o.ben), find(&o.owner)), (0, 1, 1));
    assert!(matches!(o.s.change(|tx| cards::edit(tx, &o.ben, card, &json!({"title": "Mine"}))), Err(Error::NotAllowed(_))));
    assert!(matches!(o.s.change(|tx| boards::set_person(tx, &o.aisyah, o.board, o.outsider.id, Some("member"))), Err(Error::NotAllowed(_))));
    // Watching is allowed to someone who may only look.
    o.s.change(|tx| cards::edit(tx, &o.ben, card, &json!({"watching": true}))).unwrap();
    assert_eq!(o.s.read(|c| boards::role(c, &o.owner, o.board)).unwrap(), Some(Role::Admin));
    // A closed board isn't changed until it is opened again.
    o.s.change(|tx| boards::edit(tx, &o.owner, o.board, &json!({"closed": true}))).unwrap();
    assert!(o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, "Late", &json!({}))).is_err());
}

#[test]
fn people_hear_what_concerns_them_and_never_their_own_doing() {
    let o = office("news");
    let card = o.s.change(|tx| cards::add(tx, &o.owner, o.list, "Order cones", &json!({"people": [o.aisyah.id], "due": "2030-01-05"}))).unwrap();
    assert_eq!(kinds(&o, &o.aisyah), ["assigned"]);
    o.s.change(|tx| cards::comment(tx, &o.aisyah, card, "Two are missing, @owner. Mail me@ben.example")).unwrap();
    assert_eq!(kinds(&o, &o.owner), ["mention"], "once, though they are on the board too");
    assert_eq!(kinds(&o, &o.ben), Vec::<String>::new(), "an e-mail address isn't a mention");
    assert_eq!(kinds(&o, &o.aisyah), ["assigned"], "not told of her own comment");
    o.s.change(|tx| cards::edit(tx, &o.owner, card, &json!({"done": true, "list": o.done}))).unwrap();
    assert_eq!(kinds(&o, &o.aisyah), ["moved", "assigned"], "two changes at once are one message");
    // Someone who can't see the board can't be given its cards, nor mentioned.
    assert!(o.s.change(|tx| cards::edit(tx, &o.owner, card, &json!({"people": [o.outsider.id]}))).is_err());
    o.s.change(|tx| cards::comment(tx, &o.owner, card, "@casey look")).unwrap();
    assert!(kinds(&o, &o.outsider).is_empty());
    // Taken off the board: no more news of it.
    o.s.change(|tx| boards::set_person(tx, &o.owner, o.board, o.aisyah.id, None)).unwrap();
    let before = kinds(&o, &o.aisyah).len();
    o.s.change(|tx| cards::comment(tx, &o.owner, card, "@aisyah still there?")).unwrap();
    assert_eq!(kinds(&o, &o.aisyah).len(), before);
}

#[test]
fn a_message_waits_for_each_device_until_that_device_has_it() {
    let o = office("deliveries");
    let phone = o.s.read(|c| notices::device_at(c, "phone-aisyah")).unwrap().unwrap();
    let tablet = o.s.change(|tx| notices::add_device(tx, o.aisyah.id, "android", "tablet", "tablet-aisyah", None)).unwrap();
    o.s.change(|tx| cards::add(tx, &o.owner, o.list, "Order cones", &json!({"people": [o.aisyah.id]}))).unwrap();
    let waiting = |d: i64| o.s.read(|c| notices::waiting_for(c, d)).unwrap();
    assert_eq!((waiting(phone.id).len(), waiting(tablet).len()), (1, 1));
    let n = waiting(phone.id)[0].notice;
    o.s.change(|tx| notices::delivered(tx, phone.id, &[n])).unwrap();
    assert_eq!((waiting(phone.id).len(), waiting(tablet).len()), (0, 1));
    // Read on one of them: the other needn't ring any more.
    o.s.change(|tx| notices::read(tx, o.aisyah.id, Some(n), None)).unwrap();
    assert_eq!(waiting(tablet).len(), 0);
    // The same phone with someone else signed in no longer hears the first person's news.
    o.s.change(|tx| notices::add_device(tx, o.ben.id, "android", "phone", "phone-aisyah", None)).unwrap();
    o.s.change(|tx| cards::add(tx, &o.owner, o.list, "Again", &json!({"people": [o.aisyah.id]}))).unwrap();
    let now_bens = o.s.read(|c| notices::device_at(c, "phone-aisyah")).unwrap().unwrap();
    assert_eq!((now_bens.person, waiting(now_bens.id).len()), (o.ben.id, 0));
    // Whoever left hears nothing at all.
    o.s.change(|tx| people::change(tx, o.aisyah.id, None, None, Some(false))).unwrap();
    assert!(o.s.read(|c| notices::device_at(c, "tablet-aisyah")).unwrap().is_none());
}

#[test]
fn quiet_hours_and_kinds_turned_off() {
    let night = json!({"quiet": {"from": "20:00", "to": "07:00"}});
    let q = |p: &serde_json::Value, t: &str| notices::quiet_until(p, at(t)).map(|t| t.format("%Y-%m-%dT%H:%M").to_string());
    assert_eq!(q(&night, "2026-12-24T21:15").as_deref(), Some("2026-12-25T07:00"));
    assert_eq!(q(&night, "2026-12-24T06:59").as_deref(), Some("2026-12-24T07:00"));
    assert_eq!(q(&night, "2026-12-24T07:00"), None);
    assert_eq!(q(&json!({"quiet": {"from": "12:00", "to": "13:00"}}), "2026-12-24T12:30").as_deref(), Some("2026-12-24T13:00"));
    assert_eq!(q(&json!({}), "2026-12-24T12:30"), None);
    let o = office("off");
    o.s.change(|tx| people::set_prefs(tx, o.aisyah.id, &json!({"off": ["assigned"]}))).unwrap();
    o.s.change(|tx| cards::add(tx, &o.owner, o.list, "Quietly", &json!({"people": [o.aisyah.id]}))).unwrap();
    assert!(kinds(&o, &o.aisyah).is_empty());
    assert!(o.s.change(|tx| people::set_prefs(tx, o.aisyah.id, &json!({"quiet": {"from": "late", "to": "07:00"}}))).is_err());
}

#[test]
fn reminders_come_once_and_the_summary_is_never_empty() {
    assert_eq!(reminders::step("2026-12-24T17:00", at("2026-12-23T17:30")), Some("day"));
    assert_eq!(reminders::step("2026-12-24T17:00", at("2026-12-24T09:00")), None);
    assert_eq!(reminders::step("2026-12-24T17:00", at("2026-12-24T16:00")), Some("hour"));
    assert_eq!(reminders::step("2026-12-24T17:00", at("2026-12-24T17:00")), None);
    assert_eq!(reminders::step("2026-12-24", at("2026-12-24T07:59")), None);
    assert_eq!(reminders::step("2026-12-24", at("2026-12-24T08:00")), Some("today"));
    let o = office("clock");
    let add = |title: &str, due: &str, more: serde_json::Value| {
        let mut m = more;
        m["due"] = json!(due);
        m["people"] = json!([o.aisyah.id]);
        o.s.change(|tx| cards::add(tx, &o.owner, o.list, title, &m)).unwrap()
    };
    let today = add("Due today", "2026-12-24", json!({}));
    add("Overdue", "2026-12-20", json!({}));
    add("Finished", "2026-12-24", json!({"done": true}));
    add("Archived", "2026-12-23", json!({"archived": true}));
    o.s.change(|tx| notices::read(tx, o.aisyah.id, None, Some(i64::MAX))).unwrap();
    let run = |t: &str| o.s.change(|tx| reminders::run(tx, at(t))).unwrap();
    assert_eq!((run("2026-12-24T08:01"), run("2026-12-24T08:02")), (1, 0));
    assert_eq!((run("2026-12-24T12:00"), run("2026-12-24T12:01")), (1, 0), "only aisyah has something to do");
    let all = o.s.read(|c| notices::list(c, o.aisyah.id, None, 1)).unwrap();
    assert_eq!(all["notices"][0]["title"], "1 due today, 1 overdue");
    // Completed, it is out of the next day's summary; reopened, it is back.
    o.s.change(|tx| cards::edit(tx, &o.owner, today, &json!({"done": true}))).unwrap();
    run("2026-12-25T12:00");
    let title = || o.s.read(|c| notices::list(c, o.aisyah.id, None, 1)).unwrap()["notices"][0]["title"].as_str().unwrap().to_string();
    assert_eq!(title(), "1 overdue");
    o.s.change(|tx| cards::edit(tx, &o.owner, today, &json!({"done": false}))).unwrap();
    run("2026-12-26T12:00");
    assert_eq!(title(), "2 overdue");
    add("Next", "2026-12-28", json!({}));
    run("2026-12-27T12:00");
    assert_eq!(title(), "2 overdue, 1 due tomorrow");
    assert_eq!((cards::day_words("2020-02-03"), cards::day_words("2020-02-03T07:30").as_str()), ("Mon 3 Feb 2020".to_string(), "Mon 3 Feb 2020 at 07:30"));
}

#[test]
fn boards_of_the_first_version_come_along() {
    let dir = std::env::temp_dir().join(format!("staff-board-upgrade-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = rusqlite::Connection::open(dir.join(board_store::DB_FILE)).unwrap();
    c.execute_batch(include_str!("../src/schema.sql")).unwrap();
    c.execute_batch(
        "INSERT INTO people (id, username, name, password, role, created) VALUES (1,'o','Olga','x','owner','t'), (2,'s','Star','x','member','t'), (3,'a','Added','x','member','t'), (4,'n','New name','x','member','t');
         INSERT INTO boards (id, name, colour, open_to_all, created) VALUES (1,'Open','blue',1,'t'), (2,'Renamed on','blue',1,'t'), (3,'Closed circle','blue',0,'t');
         INSERT INTO board_people (board, person, role, starred, watching) VALUES (1,1,'admin',1,1), (1,2,'member',1,0), (1,3,'member',1,0), (1,4,'member',0,0), (2,4,'member',1,0), (3,2,'member',0,1);
         INSERT INTO activity (board, person, via, what, words, at) VALUES (1,1,'person','board.person','made Added a member of the board','t'), (2,1,'person','board.person','made Old name a member of the board','t');
         INSERT INTO lists (id, board, name, pos) VALUES (1,1,'L',1);
         INSERT INTO cards (board, list, number, title, pos, created, updated) VALUES (1,1,1,'Kept',1,'t','t');
         PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(c);
    let s = Store::open(&dir).unwrap();
    let on = |b: i64| s.read(|c| Ok(c.prepare("SELECT person FROM board_people WHERE board = ?1 ORDER BY person")?.query_map([b], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?)).unwrap();
    assert_eq!((on(1), on(2), on(3)), (vec![1, 3, 4], vec![4], vec![2]), "only who has a place by a star alone loses it; in doubt they keep it");
    let star = s.read(|c| people::by_id(c, 2)).unwrap().me();
    let b = s.read(|c| boards::full(c, &star, 1, false)).unwrap();
    assert_eq!((b["starred"].as_bool(), b["cards"][0]["title"].as_str()), (Some(true), Some("Kept")));
    drop(s);
    assert!(Store::open(&dir).is_ok(), "and a second start changes nothing more");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cards_keep_their_order_however_often_they_are_moved() {
    let o = office("order");
    let ids: Vec<i64> = (0..4).map(|n| o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, &format!("Card {n}"), &json!({}))).unwrap()).collect();
    let order = || -> Vec<i64> { o.s.read(|c| boards::full(c, &o.aisyah, o.board, false)).unwrap()["cards"].as_array().unwrap().iter().filter(|c| c["list"] == o.list).map(|c| c["id"].as_i64().unwrap()).collect() };
    // Always between the same two, until there is no room left and the list is spread out.
    let mut expect = ids.clone();
    for n in 0..120 {
        let moving = expect[if n % 2 == 0 { 3 } else { 2 }];
        o.s.change(|tx| cards::edit(tx, &o.aisyah, moving, &json!({"list": o.list, "before": expect[1]}))).unwrap();
        let before = expect[1];
        expect.retain(|i| *i != moving);
        let at = expect.iter().position(|i| *i == before).unwrap();
        expect.insert(at, moving);
        assert_eq!(order(), expect, "after move {n}");
    }
    o.s.change(|tx| cards::edit(tx, &o.aisyah, ids[0], &json!({"list": o.done, "before": null}))).unwrap();
    assert_eq!(order().len(), 3);
    // Written over someone else's text: refused, and nothing is lost.
    let v = o.s.read(|c| cards::full(c, &o.aisyah, ids[1])).unwrap()["version"].clone();
    o.s.change(|tx| cards::edit(tx, &o.owner, ids[1], &json!({"description": "From the owner"}))).unwrap();
    assert!(matches!(o.s.change(|tx| cards::edit(tx, &o.aisyah, ids[1], &json!({"description": "From me", "version": v}))), Err(Error::Stale(_))));
}

#[test]
fn there_is_always_an_owner() {
    let o = office("owner");
    assert!(o.s.change(|tx| people::change(tx, o.owner.id, None, None, Some(false))).is_err());
    assert!(o.s.change(|tx| people::change(tx, o.owner.id, None, Some(false), None)).is_err());
    o.s.change(|tx| people::change(tx, o.aisyah.id, None, Some(true), None)).unwrap();
    o.s.change(|tx| people::change(tx, o.owner.id, None, Some(false), None)).unwrap();
}

#[test]
fn a_star_gives_nobody_a_place_on_a_board() {
    let o = office("star");
    let open = o.s.change(|tx| boards::create(tx, &o.owner, "Open", "blue", true, &["To do"])).unwrap();
    o.s.change(|tx| boards::edit(tx, &o.outsider, open, &json!({"starred": true, "watching": true}))).unwrap();
    assert_eq!(o.s.read(|c| boards::full(c, &o.outsider, open, false)).unwrap()["starred"], true);
    o.s.change(|tx| boards::edit(tx, &o.owner, open, &json!({"open_to_all": false}))).unwrap();
    assert!(matches!(o.s.read(|c| boards::may_see(c, &o.outsider, open)), Err(Error::Gone)));
    let list = o.s.read(|c| boards::lists(c, open, false)).unwrap()[0]["id"].as_i64().unwrap();
    o.s.change(|tx| cards::add(tx, &o.owner, list, "Not for everyone", &json!({}))).unwrap();
    assert!(kinds(&o, &o.outsider).is_empty(), "and watching it tells them nothing any more");
}

#[test]
fn who_can_no_longer_see_a_board_loses_its_cards_and_its_reminders() {
    let o = office("limited");
    let open = o.s.change(|tx| boards::create(tx, &o.owner, "Wages", "blue", true, &["To do"])).unwrap();
    let list = o.s.read(|c| boards::lists(c, open, false)).unwrap()[0]["id"].as_i64().unwrap();
    let card = o.s.change(|tx| cards::add(tx, &o.owner, list, "Secret raise", &json!({"due": "2027-01-05", "people": [o.outsider.id, o.owner.id]}))).unwrap();
    o.s.change(|tx| notices::read(tx, o.outsider.id, None, Some(i64::MAX))).unwrap();
    o.s.change(|tx| boards::edit(tx, &o.owner, open, &json!({"open_to_all": false}))).unwrap();
    let k = o.s.read(|c| cards::full(c, &o.owner, card)).unwrap();
    assert_eq!(k["people"].as_array().unwrap().len(), 1, "only the owner keeps it");
    // Also when an old database still has the row.
    o.s.change(|tx| Ok(tx.execute("INSERT INTO card_people (card, person) VALUES (?1, ?2)", [card, o.outsider.id])?)).unwrap();
    o.s.change(|tx| reminders::run(tx, at("2027-01-05T12:30"))).unwrap();
    assert!(kinds(&o, &o.outsider).is_empty(), "neither the reminder nor the summary");
    assert_eq!(kinds(&o, &o.owner), ["digest", "due"]);
    // An owner who becomes a member keeps only what a member sees.
    let second = o.s.change(|tx| people::add(tx, "second", "Second", "x", true, false)).unwrap();
    o.s.change(|tx| cards::edit(tx, &o.owner, card, &json!({"people": [second]}))).unwrap();
    o.s.change(|tx| people::change(tx, second, None, Some(false), None)).unwrap();
    assert!(o.s.read(|c| cards::full(c, &o.owner, card)).unwrap()["people"].as_array().unwrap().is_empty());
}

#[test]
fn a_new_password_ends_every_key() {
    let o = office("keys");
    let id = o.aisyah.id;
    let keys = |hash: &str| o.s.change(|tx| { board_store::ai::add(tx, id, "Laptop", hash, true)?; people::set_feed(tx, id, Some(&format!("feed-{hash}")))?; notices::add_device(tx, id, "ios", "phone", &format!("dev-{hash}"), None) }).unwrap();
    let left = |hash: &str| o.s.read(|c| Ok((board_store::ai::whose(c, hash)?.is_some(), people::of_feed(c, &format!("feed-{hash}"))?.is_some(), notices::device_at(c, &format!("dev-{hash}"))?.is_some()))).unwrap();
    keys("a");
    assert_eq!(left("a"), (true, true, true));
    o.s.change(|tx| people::set_password(tx, id, "new", false, None)).unwrap();
    assert_eq!(left("a"), (false, false, false));
    keys("b");
    o.s.change(|tx| people::end_others(tx, id, "this session")).unwrap();
    assert_eq!(left("b"), (false, false, false));
}

#[test]
fn a_card_goes_to_another_board_with_everything_that_may_go() {
    let o = office("carry");
    let other = o.s.change(|tx| boards::create(tx, &o.aisyah, "Workshop", "teal", false, &["Inbox"])).unwrap();
    let inbox = o.s.read(|c| boards::lists(c, other, false)).unwrap()[0]["id"].as_i64().unwrap();
    let urgent = o.s.change(|tx| boards::add_label(tx, &o.owner, o.board, "Crane", "teal")).unwrap();
    let card = o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, "Fix the winch", &json!({"people": [o.aisyah.id, o.ben.id], "labels": [urgent], "due": "2027-02-01"}))).unwrap();
    o.s.change(|tx| cards::add_checklist(tx, &o.aisyah, card, "Steps", &["One".into(), "Two".into()])).unwrap();
    o.s.change(|tx| cards::comment(tx, &o.aisyah, card, "It squeaks")).unwrap();
    assert!(o.s.change(|tx| cards::edit(tx, &o.ben, card, &json!({"list": inbox}))).is_err(), "a viewer can't");
    // Someone who can't use the other board can't put a card there, nor learn that it exists.
    let casey_on = o.s.change(|tx| boards::set_person(tx, &o.owner, o.board, o.outsider.id, Some("member")));
    assert!(casey_on.is_ok());
    assert!(matches!(o.s.change(|tx| cards::edit(tx, &o.outsider, card, &json!({"list": inbox}))), Err(Error::Gone)));
    assert!(matches!(o.s.change(|tx| cards::copy(tx, &o.outsider, card, inbox, None)), Err(Error::Gone)));

    let copy = o.s.change(|tx| cards::copy(tx, &o.aisyah, card, inbox, Some("Fix the other winch"))).unwrap();
    o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"list": inbox}))).unwrap();
    let (k, z) = o.s.read(|c| Ok((cards::full(c, &o.aisyah, card)?, cards::full(c, &o.aisyah, copy)?))).unwrap();
    for x in [&k, &z] {
        assert_eq!((x["board"].as_i64(), x["due"].as_str(), x["labels"][0]["name"].as_str()), (Some(other), Some("2027-02-01"), Some("Crane")));
        assert_eq!(x["people"].as_array().unwrap().len(), 1, "Ben isn't on that board");
        assert_eq!(x["checklists"][0]["items"].as_array().unwrap().len(), 2);
    }
    assert_eq!((k["comments"].as_array().unwrap().len(), z["comments"].as_array().unwrap().len()), (1, 0));
    assert_eq!(k["labels"][0]["id"], z["labels"][0]["id"], "the label was made there once");
    assert!(matches!(o.s.read(|c| cards::full(c, &o.ben, card)), Err(Error::Gone)));
    let told = o.s.read(|c| boards::activity(c, &o.ben, o.board, None, 100)).unwrap();
    assert!(told.iter().all(|a| a["card"] != json!(card) && !a["words"].as_str().unwrap().contains("Workshop")), "the old board doesn't show it any more, nor where it went");
    // Archived lists take nothing, and a card doesn't come back into one unseen.
    o.s.change(|tx| cards::edit(tx, &o.aisyah, copy, &json!({"archived": true}))).unwrap();
    o.s.change(|tx| boards::edit_list(tx, &o.aisyah, inbox, &json!({"archived": true}))).unwrap();
    assert!(o.s.change(|tx| cards::edit(tx, &o.aisyah, copy, &json!({"archived": false}))).is_err());
}

#[test]
fn work_that_repeats_comes_back_once() {
    let o = office("repeat");
    let card = o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, "Weekly report", &json!({"people": [o.aisyah.id]}))).unwrap();
    assert!(o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"repeats": "week"}))).is_err(), "it needs a date");
    assert!(o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"due": "2020-01-31T12:00", "repeats": "sometimes"}))).is_err());
    o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"start": "2020-01-30", "due": "2020-01-31T12:00", "repeats": "month"}))).unwrap();
    let steps = o.s.change(|tx| cards::add_checklist(tx, &o.aisyah, card, "Steps", &["Count".into()])).unwrap();
    let item = o.s.read(|c| cards::full(c, &o.aisyah, card)).unwrap()["checklists"][0]["items"][0]["id"].as_i64().unwrap();
    o.s.change(|tx| cards::edit_item(tx, &o.aisyah, item, &json!({"done": true}))).unwrap();
    assert!(steps > 0);
    // Moved to Done first, then completed: the next one still goes where the work starts.
    o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"list": o.done}))).unwrap();
    o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"done": true}))).unwrap();
    let find = || o.s.read(|c| cards::find(c, &o.aisyah, &Find { words: "Weekly".into(), done: Some(false), most: 9, ..Default::default() })).unwrap();
    let next = find();
    assert_eq!((next.len(), next[0]["list"].as_i64()), (1, Some(o.list)));
    let k = o.s.read(|c| cards::full(c, &o.aisyah, next[0]["id"].as_i64().unwrap())).unwrap();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let due = k["due"].as_str().unwrap();
    assert!(due[..10] >= *today && due.ends_with("T12:00") && k["start"].as_str().unwrap() < due, "{k}");
    assert_eq!((k["repeats"].as_str(), k["checklists"][0]["items"][0]["done"].as_bool(), k["people"].as_array().unwrap().len()), (Some("month"), Some(false), 1));
    // Opened again and completed again: no second one.
    for d in [false, true] {
        o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"done": d}))).unwrap();
    }
    assert_eq!(find().len(), 1);
    // Without a date it no longer repeats.
    o.s.change(|tx| cards::edit(tx, &o.aisyah, next[0]["id"].as_i64().unwrap(), &json!({"due": null}))).unwrap();
    assert!(o.s.read(|c| cards::full(c, &o.aisyah, next[0]["id"].as_i64().unwrap())).unwrap()["repeats"].is_null());
}

#[test]
fn only_what_was_put_away_first_can_be_deleted() {
    let o = office("delete");
    let card = o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, "Old", &json!({"people": [o.aisyah.id]}))).unwrap();
    let twin = o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, "Twin", &json!({}))).unwrap();
    for (k, h) in [(card, "same"), (card, "own"), (twin, "same")] {
        o.s.change(|tx| cards::attach(tx, &o.aisyah, k, "a.pdf", "application/pdf", 3, Some(h), None)).unwrap();
    }
    o.s.change(|tx| cards::comment(tx, &o.aisyah, card, "@owner look")).unwrap();
    o.s.change(|tx| cards::add_checklist(tx, &o.aisyah, card, "", &["x".into()])).unwrap();
    assert!(o.s.change(|tx| cards::remove(tx, &o.owner, card)).is_err(), "not while it is on the board");
    o.s.change(|tx| cards::edit(tx, &o.aisyah, card, &json!({"archived": true}))).unwrap();
    assert!(matches!(o.s.change(|tx| cards::remove(tx, &o.aisyah, card)), Err(Error::NotAllowed(_))), "a member can't");
    assert_eq!(o.s.change(|tx| cards::remove(tx, &o.owner, card)).unwrap(), ["own"], "what another card has too stays");
    assert!(matches!(o.s.read(|c| cards::full(c, &o.owner, card)), Err(Error::Gone)));

    assert!(o.s.change(|tx| boards::remove(tx, &o.owner, o.board)).is_err(), "not while it is open");
    o.s.change(|tx| boards::edit(tx, &o.owner, o.board, &json!({"closed": true}))).unwrap();
    assert!(o.s.change(|tx| boards::remove(tx, &o.aisyah, o.board)).is_err());
    assert_eq!(o.s.change(|tx| boards::remove(tx, &o.owner, o.board)).unwrap(), ["same"]);
    assert!(o.s.read(|c| boards::list(c, &o.owner, true)).unwrap().is_empty());
    assert_eq!(o.s.read(|c| Ok(c.query_row("SELECT (SELECT COUNT(*) FROM cards) + (SELECT COUNT(*) FROM activity) + (SELECT COUNT(*) FROM lists) + (SELECT COUNT(*) FROM notices)", [], |r| r.get::<_, i64>(0))?)).unwrap(), 0);
}

#[test]
fn a_list_is_sorted_emptied_and_copied_with_its_board() {
    let o = office("lists");
    let add = |t: &str, more: serde_json::Value| o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, t, &more)).unwrap();
    let (_b, a, c_) = (add("Beta", json!({})), add("alpha", json!({"due": "2027-03-01"})), add("Gamma", json!({"due": "2027-01-01", "people": [o.ben.id]})));
    let titles = |list: i64| -> Vec<String> { o.s.read(|c| cards::on_board(c, o.board, false)).unwrap().iter().filter(|k| k["list"] == list).map(|k| k["title"].as_str().unwrap().to_string()).collect() };
    let list = |v: serde_json::Value| o.s.change(|tx| boards::edit_list(tx, &o.aisyah, o.list, &v)).unwrap();
    list(json!({"sort": "due"}));
    assert_eq!(titles(o.list), ["Gamma", "alpha", "Beta"]);
    list(json!({"sort": "title"}));
    assert_eq!(titles(o.list), ["alpha", "Beta", "Gamma"]);
    let copy = o.s.change(|tx| cards::copy(tx, &o.aisyah, a, o.list, None)).unwrap();
    assert_eq!(titles(o.list), ["alpha", "alpha", "Beta", "Gamma"], "a copy is right below");
    o.s.change(|tx| cards::edit(tx, &o.aisyah, copy, &json!({"done": true}))).unwrap();
    o.s.change(|tx| notices::read(tx, o.ben.id, None, Some(i64::MAX))).unwrap();
    let twin = o.s.change(|tx| boards::copy(tx, &o.owner, o.board, "Site work 2", true)).unwrap();
    let b = o.s.read(|c| boards::full(c, &o.owner, twin, false)).unwrap();
    assert_eq!((b["lists"].as_array().unwrap().len(), b["cards"].as_array().unwrap().len(), b["open_to_all"].as_bool()), (2, 3, Some(false)), "without what is completed");
    assert!(kinds(&o, &o.ben).is_empty() && matches!(o.s.read(|c| boards::may_see(c, &o.ben, twin)), Err(Error::Gone)));
    list(json!({"archive_done": true}));
    list(json!({"cards_to": o.done}));
    assert_eq!((titles(o.list).len(), titles(o.done)), (0, vec!["alpha".to_string(), "Beta".into(), "Gamma".into()]));
    assert!(o.s.change(|tx| boards::edit_list(tx, &o.aisyah, o.list, &json!({"cards_to": b["lists"][0]["id"]}))).is_err(), "not to another board's list");
    // Items change places, and one becomes a card.
    o.s.change(|tx| cards::add_checklist(tx, &o.aisyah, c_, "", &["1".into(), "2".into(), "3".into()])).unwrap();
    let items = || o.s.read(|c| cards::full(c, &o.aisyah, c_)).unwrap()["checklists"][0]["items"].as_array().unwrap().iter().map(|i| (i["id"].as_i64().unwrap(), i["text"].as_str().unwrap().to_string())).collect::<Vec<_>>();
    let i = items();
    o.s.change(|tx| cards::edit_item(tx, &o.aisyah, i[2].0, &json!({"before": i[0].0}))).unwrap();
    assert_eq!(items().iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["3", "1", "2"]);
    o.s.change(|tx| cards::item_to_card(tx, &o.aisyah, i[1].0)).unwrap();
    assert_eq!((items().len(), titles(o.done).last().unwrap().as_str()), (2, "2"));
}

#[test]
fn nothing_endless_is_taken() {
    let o = office("limits");
    let card = o.s.change(|tx| cards::add(tx, &o.aisyah, o.list, "K", &json!({}))).unwrap();
    let many: Vec<String> = (0..201).map(|n| n.to_string()).collect();
    assert!(o.s.change(|tx| cards::add_checklist(tx, &o.aisyah, card, "", &many)).is_err());
    let said = o.s.change(|tx| cards::comment(tx, &o.aisyah, card, "short")).unwrap();
    assert!(o.s.change(|tx| cards::edit_comment(tx, &o.aisyah, said, Some(&"x".repeat(10_001)))).is_err());
    o.s.change(|tx| notices::read(tx, o.owner.id, None, Some(i64::MAX))).unwrap();
    o.s.change(|tx| cards::edit_comment(tx, &o.aisyah, said, Some("short, @owner"))).unwrap();
    assert_eq!(kinds(&o, &o.owner), ["mention"], "who is named only now hears of it now");
    let long = cards::file_name(&format!("{}.pdf", "é".repeat(400)));
    assert_eq!((long.chars().count(), long.ends_with("….pdf")), (200, true));
    assert_eq!(cards::file_name("https://example.invalid/a?b=c.d/e"), "https://example.invalid/a?b=c.d/e");
}
