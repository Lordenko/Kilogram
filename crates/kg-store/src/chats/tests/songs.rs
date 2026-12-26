//! Черга програвача.

use super::*;

const MUSIC: u8 = 5;

fn song(chat: i64, topic: i32, id: i32) -> Change {
    Change::New(Message {
        content: MUSIC,
        detail: format!("song {id}"),
        topic,
        file: Some(File {
            id: id.into(),
            place: vec![7],
        }),
        ..message(chat, id)
    })
}

fn ids(chats: &Chats<'_>, chat: i64, id: i32, each: u16) -> Vec<i32> {
    let songs = chats.songs(chat, id, each).unwrap();
    songs.iter().map(|song| song.id).collect()
}

/// Сусіди — лише музика того самого чату, скільки просили, і навіть коли самої пісні вже немає.
#[test]
fn a_queue_is_the_music_around() {
    with("songs", |chats| {
        apply(chats, &[peer(GROUP), dialog(GROUP, 1, 1, 0)]);
        for id in 10..20 {
            apply(chats, &[song(GROUP, 0, id * 10), new(GROUP, id * 10 + 1)]);
        }
        assert_eq!(ids(chats, GROUP, 150, 2), [130, 140, 150, 160, 170]);
        assert_eq!(ids(chats, GROUP, 100, 2), [100, 110, 120]);
        assert_eq!(ids(chats, GROUP, 190, 1), [180, 190]);
        assert_eq!(ids(chats, GROUP, 155, 1), [150, 160]);
        assert_eq!(ids(chats, PERSON, 150, 9), [0; 0]);
        let songs = chats.songs(GROUP, 150, 0).unwrap();
        assert_eq!(songs[0].title, "song 150");
        assert_eq!(songs[0].file.id, 150);
    });
}

#[test]
fn a_topic_has_its_own_queue() {
    with("songs-topic", |chats| {
        super::rooms::forum(chats);
        let forum = super::rooms::FORUM;
        for (topic, id) in [(10, 101), (20, 102), (10, 103), (20, 104), (10, 105)] {
            apply(chats, &[song(forum, topic, id)]);
        }
        assert_eq!(ids(chats, forum, 103, 5), [101, 103, 105]);
        assert_eq!(ids(chats, forum, 102, 5), [102, 104]);
    });
}
