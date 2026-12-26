CREATE TABLE ns_kv (
    kind INTEGER NOT NULL CHECK (kind BETWEEN 1 AND 65535),
    id INTEGER NOT NULL CHECK (id BETWEEN 0 AND 4294967295),
    name_tag BLOB NOT NULL CHECK (length(name_tag) = 32),
    sealed BLOB NOT NULL CHECK (length(sealed) BETWEEN 105 AND 67625),
    PRIMARY KEY (kind, id, name_tag)
) STRICT, WITHOUT ROWID;
CREATE TABLE media (
    id INTEGER PRIMARY KEY CHECK (id > 0),
    state INTEGER NOT NULL CHECK (state IN (0, 1, 2)),
    format INTEGER NOT NULL CHECK (format = 1),
    size INTEGER NOT NULL CHECK (size > 0),
    key BLOB NOT NULL CHECK (length(key) = 105),
    extents BLOB NOT NULL CHECK (length(extents) BETWEEN 8 AND 8192 AND length(extents) % 8 = 0)
) STRICT;
CREATE INDEX media_unfinished ON media (state) WHERE state <> 1;
CREATE TABLE tg_sync (
    space INTEGER PRIMARY KEY CHECK (space BETWEEN 0 AND 4294967295),
    pts INTEGER NOT NULL,
    qts INTEGER NOT NULL,
    date INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    listed INTEGER NOT NULL CHECK (listed IN (0, 1))
, tags INTEGER NOT NULL DEFAULT 0 CHECK (tags IN (0, 1))) STRICT;
CREATE TABLE tg_channel (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    pts INTEGER NOT NULL,
    behind INTEGER NOT NULL CHECK (behind IN (0, 1)),
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_peer (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    hash INTEGER,
    kind INTEGER NOT NULL,
    title TEXT NOT NULL,
    flags INTEGER NOT NULL,
    layer INTEGER NOT NULL,
    tl BLOB NOT NULL,
    PRIMARY KEY (space, id)
) STRICT;
CREATE TABLE tg_dialog (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    top INTEGER NOT NULL,
    counted INTEGER NOT NULL,
    read_in INTEGER NOT NULL,
    read_out INTEGER NOT NULL,
    told INTEGER NOT NULL,
    unread INTEGER NOT NULL CHECK (unread >= 0),
    marked INTEGER NOT NULL CHECK (marked IN (0, 1)),
    pinned INTEGER NOT NULL,
    archived INTEGER NOT NULL CHECK (archived IN (0, 1)),
    date INTEGER NOT NULL, topics INTEGER NOT NULL DEFAULT 0 CHECK (topics IN (0, 1)), pins INTEGER NOT NULL DEFAULT 0 CHECK (pins IN (0, 1)), guest INTEGER NOT NULL DEFAULT 0 CHECK (guest IN (0, 1)), blank INTEGER NOT NULL DEFAULT 0 CHECK (blank IN (0, 1)), mentions INTEGER NOT NULL DEFAULT 0 CHECK (mentions >= 0), reactions INTEGER NOT NULL DEFAULT 0 CHECK (reactions >= 0), scene BLOB NOT NULL DEFAULT x'', lives INTEGER NOT NULL DEFAULT 0, flat INTEGER NOT NULL DEFAULT 0 CHECK (flat IN (0, 1)),
    PRIMARY KEY (space, chat)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_dialog_order ON tg_dialog (space, archived, pinned DESC, date DESC, chat);
CREATE TABLE tg_message (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL CHECK (id > 0),
    date INTEGER NOT NULL,
    sender INTEGER NOT NULL,
    out INTEGER NOT NULL CHECK (out IN (0, 1)),
    content INTEGER NOT NULL,
    text TEXT NOT NULL,
    detail TEXT NOT NULL,
    reply INTEGER,
    quote TEXT NOT NULL,
    edited INTEGER NOT NULL CHECK (edited IN (0, 1)),
    expires INTEGER,
    flags INTEGER NOT NULL,
    joined INTEGER NOT NULL CHECK (joined IN (0, 1)),
    layer INTEGER NOT NULL,
    tl BLOB NOT NULL, file INTEGER, place BLOB, random INTEGER, timer INTEGER, cell INTEGER, sealed BLOB, album INTEGER, topic INTEGER NOT NULL DEFAULT 0, threaded INTEGER NOT NULL DEFAULT 0 CHECK (threaded IN (0, 1)), marks BLOB NOT NULL DEFAULT x'', origin INTEGER, origin_name TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (space, chat, id)
) STRICT;
CREATE INDEX tg_message_common ON tg_message (space, id) WHERE chat > -1000000000000;
CREATE INDEX tg_message_expires ON tg_message (expires) WHERE expires IS NOT NULL;
CREATE TABLE tg_outbox (
    num INTEGER PRIMARY KEY AUTOINCREMENT,
    space INTEGER NOT NULL,
    random INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    text TEXT NOT NULL,
    reply INTEGER NOT NULL,
    date INTEGER NOT NULL,
    failed INTEGER NOT NULL CHECK (failed IN (0, 1)), content INTEGER NOT NULL DEFAULT 0, detail TEXT NOT NULL DEFAULT '', media INTEGER, size INTEGER NOT NULL DEFAULT 0, width INTEGER NOT NULL DEFAULT 0, height INTEGER NOT NULL DEFAULT 0, album INTEGER, seconds INTEGER NOT NULL DEFAULT 0, length INTEGER NOT NULL DEFAULT 0, wave BLOB NOT NULL DEFAULT x'', topic INTEGER NOT NULL DEFAULT 0, marks BLOB NOT NULL DEFAULT x'', source INTEGER NOT NULL DEFAULT 0, source_id INTEGER NOT NULL DEFAULT 0, bare INTEGER NOT NULL DEFAULT 0 CHECK (bare BETWEEN 0 AND 2), cover BLOB NOT NULL DEFAULT x'', quiet INTEGER NOT NULL DEFAULT 0 CHECK (quiet IN (0, 1)), spoiler INTEGER NOT NULL DEFAULT 0 CHECK (spoiler IN (0, 1)), doc INTEGER NOT NULL DEFAULT 0, quote TEXT NOT NULL DEFAULT '', quote_marks BLOB NOT NULL DEFAULT x'', quote_at INTEGER NOT NULL DEFAULT 0, excerpt TEXT NOT NULL DEFAULT '', edit INTEGER NOT NULL DEFAULT 0, later INTEGER NOT NULL DEFAULT 0,
    UNIQUE (space, random)
) STRICT;
CREATE INDEX tg_outbox_chat ON tg_outbox (space, chat, num);
CREATE INDEX tg_message_file ON tg_message (space, file) WHERE file IS NOT NULL;
CREATE TABLE tg_file (
    space INTEGER NOT NULL,
    file INTEGER NOT NULL,
    media INTEGER NOT NULL UNIQUE,
    size INTEGER NOT NULL CHECK (size >= 0),
    used INTEGER NOT NULL, held INTEGER NOT NULL DEFAULT 0 CHECK (held IN (0, 1)),
    PRIMARY KEY (space, file)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_opened (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE secret_ring (
    slot INTEGER PRIMARY KEY CHECK (slot IN (0, 1)),
    hard INTEGER NOT NULL CHECK (hard IN (0, 1)),
    sealed BLOB NOT NULL
) STRICT;
CREATE TABLE secret_dead (
    cell INTEGER PRIMARY KEY CHECK (cell BETWEEN 0 AND 511),
    burning INTEGER NOT NULL CHECK (burning IN (0, 1))
) STRICT;
CREATE TABLE tg_inbox (
    space INTEGER PRIMARY KEY,
    extents BLOB NOT NULL,
    cell INTEGER,
    sealed BLOB
) STRICT;
CREATE INDEX tg_message_random ON tg_message (space, chat, random) WHERE random IS NOT NULL;
CREATE INDEX tg_message_cell ON tg_message (cell) WHERE cell IS NOT NULL;
CREATE TABLE tg_secret (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    user INTEGER NOT NULL,
    own INTEGER NOT NULL CHECK (own IN (0, 1)),
    stage INTEGER NOT NULL,
    timer INTEGER NOT NULL,
    date INTEGER NOT NULL,
    next INTEGER NOT NULL,
    print BLOB NOT NULL,
    body INTEGER NOT NULL,
    cell INTEGER NOT NULL,
    sealed BLOB NOT NULL,
    read_upto INTEGER NOT NULL,
    read_at INTEGER NOT NULL,
    PRIMARY KEY (space, chat)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_goodbye (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    for_all INTEGER NOT NULL CHECK (for_all IN (0, 1)),
    PRIMARY KEY (space, chat)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_packet (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    number INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    random INTEGER NOT NULL,
    service INTEGER NOT NULL CHECK (service IN (0, 1)),
    message INTEGER,
    sent INTEGER NOT NULL CHECK (sent IN (0, 1)),
    print INTEGER NOT NULL,
    cell INTEGER,
    sealed BLOB, carries INTEGER NOT NULL DEFAULT 0 CHECK (carries IN (0, 1)),
    PRIMARY KEY (space, chat, number)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_packet_cell ON tg_packet (cell) WHERE cell IS NOT NULL;
CREATE INDEX tg_packet_message ON tg_packet (space, chat, message) WHERE message IS NOT NULL;
CREATE TABLE tg_early (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    number INTEGER NOT NULL,
    date INTEGER NOT NULL,
    cell INTEGER NOT NULL,
    sealed BLOB NOT NULL, carries INTEGER NOT NULL DEFAULT 0 CHECK (carries IN (0, 1)),
    PRIMARY KEY (space, chat, number)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_group (
    space INTEGER NOT NULL,
    version INTEGER NOT NULL,
    g INTEGER NOT NULL,
    p BLOB NOT NULL,
    PRIMARY KEY (space, version)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_message_gone AFTER DELETE ON tg_message WHEN OLD.cell IS NOT NULL BEGIN
    UPDATE tg_packet SET cell = NULL, sealed = NULL
        WHERE space = OLD.space AND chat = OLD.chat AND message = OLD.id;
    INSERT OR IGNORE INTO secret_dead SELECT OLD.cell, 0
        WHERE NOT EXISTS (SELECT 1 FROM tg_secret WHERE body = OLD.cell);
END;
CREATE TRIGGER tg_packet_gone AFTER DELETE ON tg_packet WHEN OLD.cell IS NOT NULL BEGIN
    INSERT OR IGNORE INTO secret_dead SELECT OLD.cell, 0
        WHERE NOT EXISTS (SELECT 1 FROM tg_secret WHERE body = OLD.cell)
            AND NOT EXISTS (SELECT 1 FROM tg_message WHERE cell = OLD.cell);
END;
CREATE TRIGGER tg_early_gone AFTER DELETE ON tg_early BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;
CREATE TRIGGER tg_secret_gone AFTER DELETE ON tg_secret BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0), (OLD.body, 0);
END;
CREATE TRIGGER tg_secret_moved AFTER UPDATE OF cell ON tg_secret WHEN OLD.cell <> NEW.cell BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;
CREATE TRIGGER tg_inbox_moved AFTER UPDATE OF cell ON tg_inbox WHEN OLD.cell IS NOT NULL BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;
CREATE TRIGGER tg_inbox_gone AFTER DELETE ON tg_inbox WHEN OLD.cell IS NOT NULL BEGIN
    INSERT OR IGNORE INTO secret_dead VALUES (OLD.cell, 0);
END;
CREATE TABLE tg_heard (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_mute (
    space INTEGER NOT NULL,
    scope INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    until INTEGER NOT NULL,
    PRIMARY KEY (space, scope, chat)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_message_topic ON tg_message (space, chat, topic, id) WHERE topic <> 0;
CREATE INDEX tg_message_pinned ON tg_message (space, chat, id) WHERE flags & 4096 <> 0;
CREATE TABLE tg_topic (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL CHECK (id > 0),
    title TEXT NOT NULL,
    color INTEGER NOT NULL,
    icon INTEGER NOT NULL,
    flags INTEGER NOT NULL,
    top INTEGER NOT NULL,
    counted INTEGER NOT NULL,
    read_in INTEGER NOT NULL,
    read_out INTEGER NOT NULL,
    told INTEGER NOT NULL,
    unread INTEGER NOT NULL CHECK (unread >= 0),
    pinned INTEGER NOT NULL,
    muted INTEGER,
    date INTEGER NOT NULL, mentions INTEGER NOT NULL DEFAULT 0 CHECK (mentions >= 0), reactions INTEGER NOT NULL DEFAULT 0 CHECK (reactions >= 0), peer INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_draft (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    topic INTEGER NOT NULL,
    text TEXT NOT NULL,
    marks BLOB NOT NULL,
    reply INTEGER NOT NULL,
    date INTEGER NOT NULL,
    told INTEGER NOT NULL CHECK (told IN (0, 1)), quote TEXT NOT NULL DEFAULT '', quote_marks BLOB NOT NULL DEFAULT x'', quote_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (space, chat, topic)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_folder (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    place INTEGER NOT NULL,
    title TEXT NOT NULL,
    emoticon TEXT NOT NULL,
    flags INTEGER NOT NULL,
    layer INTEGER NOT NULL,
    tl BLOB NOT NULL, color INTEGER,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_folder_chat (
    space INTEGER NOT NULL,
    folder INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    how INTEGER NOT NULL CHECK (how >= -1),
    PRIMARY KEY (space, folder, chat)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_extra (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    rank TEXT NOT NULL,
    poll INTEGER,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_extra_poll ON tg_extra (space, poll) WHERE poll IS NOT NULL;
CREATE TABLE tg_reaction (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    place INTEGER NOT NULL,
    emoji TEXT NOT NULL,
    custom INTEGER NOT NULL,
    count INTEGER NOT NULL CHECK (count >= 0),
    mine INTEGER,
    PRIMARY KEY (space, chat, id, place)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_poll (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    question TEXT NOT NULL,
    flags INTEGER NOT NULL,
    closes INTEGER NOT NULL,
    total INTEGER NOT NULL CHECK (total >= 0),
    solution TEXT NOT NULL,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_answer (
    space INTEGER NOT NULL,
    poll INTEGER NOT NULL,
    place INTEGER NOT NULL,
    text TEXT NOT NULL,
    option BLOB NOT NULL,
    voters INTEGER,
    flags INTEGER NOT NULL,
    PRIMARY KEY (space, poll, place)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_message_bare AFTER DELETE ON tg_message BEGIN
    DELETE FROM tg_reaction WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
    DELETE FROM tg_extra WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
END;
CREATE TRIGGER tg_extra_gone AFTER DELETE ON tg_extra WHEN OLD.poll IS NOT NULL BEGIN
    DELETE FROM tg_poll WHERE space = OLD.space AND id = OLD.poll
        AND NOT EXISTS (SELECT 1 FROM tg_extra WHERE space = OLD.space AND poll = OLD.poll);
END;
CREATE TRIGGER tg_poll_gone AFTER DELETE ON tg_poll BEGIN
    DELETE FROM tg_answer WHERE space = OLD.space AND poll = OLD.id;
END;
CREATE TABLE tg_small (
    id INTEGER PRIMARY KEY,
    space INTEGER NOT NULL,
    data BLOB NOT NULL
) STRICT;
CREATE TABLE tg_place (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    topic INTEGER NOT NULL,
    id INTEGER NOT NULL CHECK (id >= 0),
    shift INTEGER NOT NULL,
    rank INTEGER NOT NULL,
    open INTEGER NOT NULL CHECK (open IN (0, 1)),
    PRIMARY KEY (space, chat, topic)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_place_chat AFTER DELETE ON tg_dialog BEGIN
    DELETE FROM tg_place WHERE space = OLD.space AND chat = OLD.chat;
END;
CREATE TABLE tg_face (
    space INTEGER NOT NULL,
    peer INTEGER NOT NULL,
    photo INTEGER NOT NULL,
    dc INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    used INTEGER NOT NULL DEFAULT 0,
    size INTEGER NOT NULL DEFAULT 0,
    data BLOB,
    PRIMARY KEY (space, peer)
) STRICT;
CREATE INDEX tg_face_used ON tg_face (used, space, peer, size) WHERE size > 0;
CREATE INDEX tg_small_id ON tg_small (id);
CREATE TABLE tg_doc (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    content INTEGER NOT NULL,
    place BLOB NOT NULL,
    emoji TEXT NOT NULL,
    flags INTEGER NOT NULL,
    UNIQUE (space, id)
) STRICT;
CREATE TABLE tg_set (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    version INTEGER NOT NULL,
    title TEXT NOT NULL,
    count INTEGER NOT NULL CHECK (count >= 0),
    flags INTEGER NOT NULL,
    cover INTEGER NOT NULL,
    UNIQUE (space, id)
) STRICT;
CREATE TABLE tg_shelf (
    space INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    owner INTEGER NOT NULL,
    hash INTEGER NOT NULL,
    items BLOB NOT NULL,
    PRIMARY KEY (space, kind, owner)
) STRICT;
CREATE INDEX tg_message_music ON tg_message (space, chat, id) WHERE content = 5;
CREATE TABLE tg_reach (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    body BLOB NOT NULL,
    who BLOB NOT NULL,
    card BLOB NOT NULL,
    page INTEGER NOT NULL,
    talk INTEGER NOT NULL,
    count INTEGER NOT NULL CHECK (count >= 0),
    top INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_reach_page ON tg_reach (space, page) WHERE page <> 0;
CREATE TABLE tg_board (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    topic INTEGER NOT NULL,
    id INTEGER NOT NULL,
    used INTEGER NOT NULL CHECK (used IN (0, 1)),
    body BLOB NOT NULL,
    PRIMARY KEY (space, chat, topic)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_inline (
    space INTEGER NOT NULL,
    bot INTEGER NOT NULL,
    PRIMARY KEY (space, bot)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_reach_gone AFTER DELETE ON tg_message BEGIN
    DELETE FROM tg_reach WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
    DELETE FROM tg_board WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
END;
CREATE UNIQUE INDEX tg_topic_peer ON tg_topic (space, chat, peer) WHERE peer <> 0;
