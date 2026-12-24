-- Step 1. Never change a step that was released: add another file and name it in STEPS (lib.rs).
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;

CREATE TABLE people (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  username TEXT NOT NULL UNIQUE COLLATE NOCASE,
  name TEXT NOT NULL,
  password TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('owner','member')),
  active INTEGER NOT NULL DEFAULT 1,
  must_change INTEGER NOT NULL DEFAULT 0,
  second_step TEXT,
  second_step_last INTEGER NOT NULL DEFAULT 0,
  prefs TEXT NOT NULL DEFAULT '{}',
  created TEXT NOT NULL
) STRICT;

CREATE TABLE recovery_codes (person INTEGER NOT NULL REFERENCES people(id), hash TEXT NOT NULL, PRIMARY KEY (person, hash)) STRICT, WITHOUT ROWID;

CREATE TABLE sessions (
  hash TEXT PRIMARY KEY,
  person INTEGER NOT NULL REFERENCES people(id),
  created TEXT NOT NULL, seen TEXT NOT NULL, expires TEXT NOT NULL,
  device TEXT NOT NULL, outside INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE boards (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  colour TEXT NOT NULL,
  open_to_all INTEGER NOT NULL DEFAULT 0,
  closed INTEGER NOT NULL DEFAULT 0,
  source TEXT UNIQUE,
  created TEXT NOT NULL,
  next_number INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE board_people (
  board INTEGER NOT NULL REFERENCES boards(id),
  person INTEGER NOT NULL REFERENCES people(id),
  role TEXT NOT NULL CHECK (role IN ('admin','member','viewer')),
  starred INTEGER NOT NULL DEFAULT 0,
  watching INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (board, person)
) STRICT, WITHOUT ROWID;

CREATE TABLE lists (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  board INTEGER NOT NULL REFERENCES boards(id),
  name TEXT NOT NULL,
  pos REAL NOT NULL,
  card_limit INTEGER,
  archived INTEGER NOT NULL DEFAULT 0,
  source TEXT
) STRICT;
CREATE INDEX lists_board ON lists(board, pos);

CREATE TABLE cards (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  board INTEGER NOT NULL REFERENCES boards(id),
  list INTEGER NOT NULL REFERENCES lists(id),
  number INTEGER NOT NULL,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  pos REAL NOT NULL,
  start TEXT, due TEXT,
  done INTEGER NOT NULL DEFAULT 0, done_at TEXT,
  archived INTEGER NOT NULL DEFAULT 0,
  created_by INTEGER REFERENCES people(id),
  created TEXT NOT NULL, updated TEXT NOT NULL,
  version INTEGER NOT NULL DEFAULT 1,
  source TEXT,
  UNIQUE (board, number)
) STRICT;
CREATE INDEX cards_list ON cards(list, pos);
CREATE INDEX cards_due ON cards(due) WHERE due IS NOT NULL AND done = 0 AND archived = 0;
CREATE INDEX cards_source ON cards(board, source) WHERE source IS NOT NULL;

CREATE TABLE card_people (card INTEGER NOT NULL REFERENCES cards(id), person INTEGER NOT NULL REFERENCES people(id), PRIMARY KEY (card, person)) STRICT, WITHOUT ROWID;
CREATE INDEX card_people_person ON card_people(person);
CREATE TABLE card_watchers (card INTEGER NOT NULL REFERENCES cards(id), person INTEGER NOT NULL REFERENCES people(id), PRIMARY KEY (card, person)) STRICT, WITHOUT ROWID;

CREATE TABLE labels (id INTEGER PRIMARY KEY AUTOINCREMENT, board INTEGER NOT NULL REFERENCES boards(id), name TEXT NOT NULL, colour TEXT NOT NULL, source TEXT) STRICT;
CREATE TABLE card_labels (card INTEGER NOT NULL REFERENCES cards(id), label INTEGER NOT NULL REFERENCES labels(id), PRIMARY KEY (card, label)) STRICT, WITHOUT ROWID;

CREATE TABLE checklists (id INTEGER PRIMARY KEY AUTOINCREMENT, card INTEGER NOT NULL REFERENCES cards(id), name TEXT NOT NULL, pos REAL NOT NULL) STRICT;
CREATE INDEX checklists_card ON checklists(card);
CREATE TABLE checks (id INTEGER PRIMARY KEY AUTOINCREMENT, checklist INTEGER NOT NULL REFERENCES checklists(id), text TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0, pos REAL NOT NULL) STRICT;
CREATE INDEX checks_list ON checks(checklist);

CREATE TABLE comments (
  id INTEGER PRIMARY KEY AUTOINCREMENT, card INTEGER NOT NULL REFERENCES cards(id), person INTEGER REFERENCES people(id),
  by_name TEXT, via TEXT NOT NULL, text TEXT NOT NULL, created TEXT NOT NULL, edited TEXT, source TEXT
) STRICT;
CREATE INDEX comments_card ON comments(card);

CREATE TABLE attachments (
  id INTEGER PRIMARY KEY AUTOINCREMENT, card INTEGER NOT NULL REFERENCES cards(id), name TEXT NOT NULL, kind TEXT NOT NULL,
  bytes INTEGER NOT NULL, hash TEXT, link TEXT, person INTEGER REFERENCES people(id), created TEXT NOT NULL
) STRICT;
CREATE INDEX attachments_card ON attachments(card);

CREATE TABLE activity (
  id INTEGER PRIMARY KEY AUTOINCREMENT, board INTEGER REFERENCES boards(id), card INTEGER REFERENCES cards(id),
  person INTEGER REFERENCES people(id), via TEXT NOT NULL, what TEXT NOT NULL, words TEXT NOT NULL, at TEXT NOT NULL
) STRICT;
CREATE INDEX activity_board ON activity(board, id);
CREATE INDEX activity_card ON activity(card, id);

-- What people are told, and to which of their devices it still has to go.
CREATE TABLE notices (
  id INTEGER PRIMARY KEY AUTOINCREMENT, person INTEGER NOT NULL REFERENCES people(id), kind TEXT NOT NULL,
  card INTEGER REFERENCES cards(id), board INTEGER REFERENCES boards(id), actor INTEGER REFERENCES people(id),
  title TEXT NOT NULL, body TEXT NOT NULL, link TEXT NOT NULL, created TEXT NOT NULL, not_before TEXT, read_at TEXT
) STRICT;
CREATE INDEX notices_person ON notices(person, id);
CREATE TABLE devices (
  id INTEGER PRIMARY KEY AUTOINCREMENT, person INTEGER NOT NULL REFERENCES people(id),
  kind TEXT NOT NULL CHECK (kind IN ('browser','android','ios')), name TEXT NOT NULL,
  address TEXT NOT NULL UNIQUE, p256dh TEXT, auth TEXT,
  created TEXT NOT NULL, seen TEXT, last_ok TEXT, trouble TEXT
) STRICT;
CREATE INDEX devices_person ON devices(person);
CREATE TABLE deliveries (
  notice INTEGER NOT NULL REFERENCES notices(id) ON DELETE CASCADE, device INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  tries INTEGER NOT NULL DEFAULT 0, next_try TEXT NOT NULL, PRIMARY KEY (notice, device)
) STRICT, WITHOUT ROWID;
CREATE INDEX deliveries_next ON deliveries(next_try);
-- So that nobody is reminded twice of the same date.
CREATE TABLE reminded (card INTEGER NOT NULL, person INTEGER NOT NULL, due TEXT NOT NULL, step TEXT NOT NULL, at TEXT NOT NULL, PRIMARY KEY (card, person, due, step)) STRICT, WITHOUT ROWID;

CREATE TABLE ai_keys (
  id INTEGER PRIMARY KEY AUTOINCREMENT, person INTEGER NOT NULL REFERENCES people(id), name TEXT NOT NULL, hash TEXT NOT NULL UNIQUE,
  may_change INTEGER NOT NULL, created TEXT NOT NULL, seen TEXT
) STRICT;
