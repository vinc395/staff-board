//! The demonstration: a made-up team with made-up work, in a folder and on a port of its own. Every
//! name in it is invented. It never leaves this computer.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use board_store::{Me, Store, boards, cards, notices, people, set};
use chrono::{Duration, Local};
use serde_json::{Value, json};

use crate::office;
use crate::server::Serve;
use crate::web::{session, settings};

/// Everyone's, in the demonstration only.
pub const PASSWORD: &str = "try-the-boards";
const MARK: &str = "Made-up boards.txt";
const READY: &str = "ready.txt";

/// Username, name and what they do.
pub const PEOPLE: [(&str, &str, &str); 6] = [
    ("aina", "Aina Zulkifli", "Office manager, an owner"),
    ("marcus", "Marcus Tan", "Site supervisor"),
    ("priya", "Priya Nair", "Project engineer"),
    ("hafiz", "Hafiz Osman", "Technician"),
    ("grace", "Grace Lim", "Purchasing"),
    ("daniel", "Daniel Foo", "Technician"),
];

fn folder(local: &Path) -> PathBuf {
    local.join("demonstration")
}

pub fn serve() -> Serve {
    Serve { port: office::DEMO_PORT, https_port: None, demo: true, ..Default::default() }
}

/// The folder with the demonstration's boards, made the first time, and again after an update.
pub fn prepare() -> Result<PathBuf> {
    prepare_in(&office::local_dir()?)
}

pub fn prepare_in(local: &Path) -> Result<PathBuf> {
    let dir = folder(local);
    let data = dir.join("data");
    if std::fs::read_to_string(dir.join(READY)).ok().as_deref() != Some(crate::VERSION) {
        clear(&dir).context("There is a demonstration of an earlier version. Close it, then try again")?;
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(MARK), "The demonstration of Staff Board. Every name and card in this folder is made up.\r\nTo remove it, choose Remove the demonstration in it.\r\n")?;
        make(&data).context("making the demonstration")?;
        std::fs::write(dir.join(READY), crate::VERSION)?;
    }
    Ok(data)
}

/// Delete the demonstration's folder, and nothing that isn't one.
fn clear(dir: &Path) -> Result<bool> {
    if !dir.exists() {
        return Ok(false);
    }
    if !dir.join(MARK).is_file() {
        if std::fs::read_dir(dir)?.next().is_none() {
            return Ok(true);
        }
        bail!("{} doesn't look like the demonstration's folder, so it was left alone", dir.display());
    }
    // The mark goes last: a deletion that was cut off can be done again.
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if e.file_name() == MARK {
            continue;
        }
        if e.file_type()?.is_dir() { std::fs::remove_dir_all(e.path())? } else { std::fs::remove_file(e.path())? }
    }
    std::fs::remove_dir_all(dir)?;
    Ok(true)
}

/// Close the demonstration if it is open, and delete it. False: there was none.
pub fn remove() -> Result<bool> {
    #[cfg(windows)]
    crate::desktop::quit_running(&[true]);
    let local = office::local_dir()?;
    let was = clear(&folder(&local)).context("The demonstration is still open. Close it, then try again")?;
    if was {
        office::forget_demo(&local)?;
    }
    Ok(was)
}

/// One card: list, title, people, labels, due (days from now, hour or none), what is special.
type Card = (usize, &'static str, &'static [&'static str], &'static [&'static str], Option<(i64, Option<u32>)>, Value);

fn make(data: &Path) -> Result<()> {
    let s = Store::open(data)?;
    let hash = session::hash_password(PASSWORD)?;
    let mut who: Vec<Me> = Vec::new();
    for (n, (username, name, _)) in PEOPLE.iter().enumerate() {
        who.push(s.change(|tx| Ok(people::by_id(tx, people::add(tx, username, name, &hash, n == 0, false)?)?.me()))?);
    }
    s.change(|tx| set(tx, settings::TEAM, Some("Harbour Works")))?;
    let site: Vec<Card> = vec![
        (0, "Order traffic cones and barriers for Dock Road", &["grace"], &["Purchasing"], Some((3, None)), json!({"description": "Twelve barriers and forty cones. The supplier needs two days' notice.\n\nDeliver to the site office, not the yard."})),
        (0, "Renew the parking permit for the drilling rig", &["marcus"], &["Permit"], Some((6, None)), json!({})),
        (0, "Ask the client for the updated drainage drawing", &["priya"], &["Waiting"], None, json!({"description": "Revision C still shows the old culvert."})),
        (1, "Set out boreholes BH-07 to BH-12", &["marcus", "hafiz"], &["Site"], Some((0, Some(17))), json!({"description": "Use the control points from last week. Check BH-09 against the gas main before marking it.", "checklist": [("Print the coordinates", true), ("Check the services drawing", true), ("Mark BH-07 to BH-09", true), ("Mark BH-10 to BH-12", false), ("Photograph every peg", false)]})),
        (1, "Repair the generator's fuel gauge", &["daniel"], &["Equipment"], Some((-2, None)), json!({"description": "It shows full whatever is in the tank."})),
        (1, "Weekly site report", &["priya"], &["Report"], Some((1, Some(12))), json!({"checklist": [("Progress", true), ("Photographs", false), ("Next week", false)]})),
        (2, "Safety briefing notes for the new crew", &["aina"], &["Report"], Some((0, None)), json!({"description": "Priya checks the lifting section."})),
        (3, "Fence around the storage area", &["hafiz"], &["Site"], Some((-3, None)), json!({"done": true})),
        (3, "Deliver the core boxes", &["daniel", "hafiz"], &["Equipment"], Some((-1, None)), json!({"done": true})),
    ];
    let office_move: Vec<Card> = vec![
        (0, "Compare three quotes for the new shelving", &["grace"], &["Purchasing"], Some((8, None)), json!({})),
        (0, "Label the keys for the store rooms", &["aina"], &[], None, json!({})),
        (1, "Plan where everyone sits", &["aina", "priya"], &[], Some((2, None)), json!({"checklist": [("Ask each team", true), ("Draw the plan", false), ("Agree it on Friday", false)]})),
        (2, "Cancel the old internet contract", &["grace"], &["Urgent"], Some((-5, None)), json!({"done": true})),
    ];
    let one = s.change(|tx| boards::create(tx, &who[0], "Site operations", "rust", false, &["To do", "In progress", "To check", "Done"]))?;
    let two = s.change(|tx| boards::create(tx, &who[0], "Moving to the new office", "teal", true, &["To do", "In progress", "Done"]))?;
    let three = s.change(|tx| boards::create(tx, &who[0], "Equipment and calibration", "blue", true, &["Due", "At the workshop", "Back"]))?;
    s.change(|tx| {
        for (n, role) in [(1, "admin"), (2, "member"), (3, "member"), (4, "member"), (5, "member")] {
            boards::set_person(tx, &who[0], one, who[n].id, Some(role))?;
        }
        for (l, c) in [("Site", "green"), ("Permit", "violet"), ("Purchasing", "teal"), ("Equipment", "blue"), ("Report", "slate")] {
            boards::add_label(tx, &who[0], one, l, c)?;
        }
        boards::add_label(tx, &who[0], two, "Purchasing", "teal")?;
        boards::edit(tx, &who[0], one, &json!({"starred": true, "description": "What happens on site this month."}))
    })?;
    put_in(&s, &who, one, site)?;
    put_in(&s, &who, two, office_move)?;
    put_in(&s, &who, three, vec![(0, "Total station: yearly check", &["marcus"], &[], Some((12, None)), json!({})), (1, "Balance B-02", &["hafiz"], &[], Some((4, None)), json!({"description": "Collect it on the way back from site."}))])?;
    let talk = [
        (1, "Set out boreholes", "BH-09 is only two metres from the gas main. @priya can we move it north?"),
        (2, "Set out boreholes", "Yes, three metres north is fine. I changed the coordinates."),
        (3, "Set out boreholes", "The first three are marked. The rest after lunch."),
        (4, "Order traffic cones", "The supplier has them in stock. @marcus is Thursday morning all right?"),
        (5, "Repair the generator", "The new gauge comes tomorrow."),
        (1, "Safety briefing notes", "@aina please add the new muster point."),
    ];
    for (n, title, text) in talk {
        s.change(|tx| {
            let k = cards::find(tx, &who[0], &cards::Find { words: title.into(), most: 1, ..Default::default() })?;
            cards::comment(tx, &who[n], k[0]["id"].as_i64().unwrap_or(0), text)
        })?;
    }
    // (Making it rang nobody: only the last few are still new.)
    for p in &who {
        s.change(|tx| {
            let l = notices::list(tx, p.id, None, 3)?;
            let oldest_new = l["notices"].as_array().and_then(|n| n.last()).and_then(|n| n["id"].as_i64()).unwrap_or(0);
            notices::read(tx, p.id, None, Some(oldest_new - 1))
        })?;
    }
    Ok(())
}

fn put_in(s: &Store, who: &[Me], board: i64, all: Vec<Card>) -> Result<()> {
    let (lists, labels) = s.read(|c| Ok((boards::lists(c, board, false)?, boards::labels(c, board)?)))?;
    for (list, title, people, marks, due, mut more) in all {
        let by = |n: &str| who.iter().find(|w| w.username == n).map(|w| w.id);
        more["people"] = people.iter().filter_map(|n| by(n)).collect();
        more["labels"] = marks.iter().filter_map(|m| labels.iter().find(|l| l["name"] == *m).map(|l| l["id"].clone())).collect();
        if let Some((days, hour)) = due {
            let day = (Local::now() + Duration::days(days)).format("%Y-%m-%d").to_string();
            more["due"] = json!(hour.map_or(day.clone(), |h| format!("{day}T{h:02}:00")));
        }
        let checks: Vec<(String, bool)> = more["checklist"].as_array().into_iter().flatten().filter_map(|i| Some((i[0].as_str()?.to_string(), i[1] == true))).collect();
        more.as_object_mut().and_then(|m| m.remove("checklist"));
        s.change(|tx| {
            let k = cards::add(tx, &who[0], lists[list]["id"].as_i64().unwrap_or(0), title, &more)?;
            if !checks.is_empty() {
                cards::add_checklist(tx, &who[0], k, "Steps", &checks.iter().map(|c| c.0.clone()).collect::<Vec<_>>())?;
                let made = cards::full(tx, &who[0], k)?;
                for (i, (_, done)) in made["checklists"][0]["items"].as_array().into_iter().flatten().zip(&checks) {
                    if *done {
                        cards::edit_item(tx, &who[1], i["id"].as_i64().unwrap_or(0), &json!({"done": true}))?;
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}
