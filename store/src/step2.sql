-- Step 2 (0.2.0). Never change a step that was released: add another file and name it in STEPS (lib.rs).

-- A star, or watching a board, is one's own business and gives nobody a place on the board.
CREATE TABLE board_marks (
  board INTEGER NOT NULL REFERENCES boards(id),
  person INTEGER NOT NULL REFERENCES people(id),
  starred INTEGER NOT NULL DEFAULT 0,
  watching INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (board, person)
) STRICT, WITHOUT ROWID;
INSERT INTO board_marks (board, person, starred, watching) SELECT board, person, starred, watching FROM board_people WHERE starred = 1 OR watching = 1;
-- Version 0.1.0 made whoever starred a board that is open to all a member of it. They keep what
-- everyone has, but not a place of their own that nobody gave them. (Someone may have been added on
-- purpose and renamed since: where a name in the board's history is nobody's now, all keep theirs.)
DELETE FROM board_people WHERE role = 'member' AND (starred = 1 OR watching = 1) AND board IN (SELECT id FROM boards WHERE open_to_all = 1 AND source IS NULL)
  AND NOT EXISTS (
    SELECT 1 FROM activity a WHERE a.board = board_people.board AND a.what = 'board.person' AND a.words LIKE 'made % a member of the board'
      AND (a.words = 'made ' || (SELECT name FROM people WHERE id = board_people.person) || ' a member of the board' OR NOT EXISTS (SELECT 1 FROM people q WHERE a.words = 'made ' || q.name || ' a member of the board')));
ALTER TABLE board_people DROP COLUMN starred;
ALTER TABLE board_people DROP COLUMN watching;

-- Work that comes back: how often, the list the next card goes to, and the day of the month it keeps to.
ALTER TABLE cards ADD COLUMN repeats TEXT;
ALTER TABLE cards ADD COLUMN repeat_list INTEGER;
ALTER TABLE cards ADD COLUMN repeat_day INTEGER;
-- (A card from Trello is known wherever it was moved to.)
CREATE INDEX cards_from ON cards(source) WHERE source IS NOT NULL;

-- One's own dates for the calendar of a phone or of Outlook, at an address only that person knows.
CREATE TABLE feeds (
  person INTEGER PRIMARY KEY REFERENCES people(id),
  hash TEXT NOT NULL UNIQUE,
  created TEXT NOT NULL, seen TEXT
) STRICT;

-- What owners can look up afterwards: who signed in from where, who was refused, who was given what.
CREATE TABLE security (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at TEXT NOT NULL,
  person INTEGER REFERENCES people(id),
  what TEXT NOT NULL, words TEXT NOT NULL, place TEXT NOT NULL DEFAULT ''
) STRICT;
