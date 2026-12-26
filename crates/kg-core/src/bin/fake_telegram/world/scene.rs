//! Хто в мережі, теми й шпалери чатів, згадки й реакції, яких ще не бачили.

use super::*;

/// Як виглядають чати вигаданого акаунта.
#[derive(Default)]
pub struct Scenery {
    status: HashMap<i64, enums::UserStatus>,
    /// Скільки учасників групи в мережі.
    crowd: HashMap<i64, i32>,
    worn: HashMap<i64, String>,
    hung: HashMap<i64, Hung>,
    /// Шпалери-фото: файл і чи розмиті.
    photos: Vec<(i64, bool)>,
    /// Своє фото профілю; 0 — немає.
    pub face: i64,
    /// Чужі реакції на свої повідомлення, яких власник ще не бачив.
    pub fresh: HashSet<(i64, i32)>,
}

struct Hung {
    wall: enums::WallPaper,
    theirs: bool,
}

/// Теми: емодзі, акцент, бульбашки й тло — світлі й темні.
type Tones = (i32, &'static [i32], &'static [i32]);
const THEMES: [(&str, Tones, Tones); 4] = [
    (
        "🐥",
        (0xe0_8a00, &[0xff_e9b3], &[0xff_f3cf, 0xff_d98a]),
        (0xff_c04d, &[0x7a_5200, 0x9c_6b00], &[0x2b_1d00, 0x1a_1200]),
    ),
    (
        "🎄",
        (
            0x2f_8f4e,
            &[0xd8_f5d0],
            &[0xb9_e2b0, 0x7f_c49a, 0xd5_ecc2, 0x8f_d0a8],
        ),
        (
            0x5f_d38a,
            &[0x1f_5a38, 0x2c_7a4c],
            &[0x0d_2417, 0x12_3322, 0x0a_1c12, 0x16_3d28],
        ),
    ),
    (
        "🔮",
        (
            0x8e_5bd6,
            &[0xec_dcff, 0xdc_c9ff],
            &[0xd9_c4ff, 0xb9_a4f5, 0xf0_d5ff],
        ),
        (
            0xb9_8cff,
            &[0x5b_3a99, 0x7a_4bc4],
            &[0x1c_1133, 0x2a_1a4d, 0x14_0c26],
        ),
    ),
    (
        "🌊",
        (0x1b_86c9, &[0xc9_ebff], &[0xa8_dcf5]),
        (0x4f_b6f0, &[0x14_4e75], &[0x08_1c2b]),
    ),
];

/// Номер, з якого йдуть шпалери тем; далі — кольорові з переліку.
const THEME_WALLS: i64 = 7000;
const PLAIN_WALLS: i64 = 8000;
const PLAIN: [&[i32]; 3] = [
    &[0x5b_8bd9],
    &[0xf6_d365, 0xfd_a085],
    &[0x84_fab0, 0x8f_d3f4, 0xa1_c4fd, 0xc2_e9fb],
];

fn paper(id: i64, colors: &[i32], dark: bool, depth: i32) -> Option<enums::WallPaper> {
    let mut settings: types::WallPaperSettings = blank(&[&[0; 4]])?;
    let color = |at: usize| colors.get(at).copied();
    settings.background_color = color(0);
    settings.second_background_color = color(1);
    settings.third_background_color = color(2);
    settings.fourth_background_color = color(3);
    // Поворот і другий колір — під одним прапорцем.
    settings.rotation = color(1).map(|_| 45);
    settings.intensity = Some(depth);
    Some(
        types::WallPaperNoFile {
            id,
            default: false,
            dark,
            settings: Some(settings.into()),
        }
        .into(),
    )
}

fn theme(number: i64, emoji: &str, light: Tones, dark: Tones) -> Option<enums::Theme> {
    let first = number.saturating_mul(2).saturating_add(THEME_WALLS);
    let settings = |(accent, bubble, back): Tones, base, id, night, depth| {
        let settings = types::ThemeSettings {
            message_colors_animated: false,
            base_theme: base,
            accent_color: accent,
            outbox_accent_color: None,
            message_colors: Some(bubble.to_vec()),
            wallpaper: Some(paper(id, back, night, depth)?),
        };
        Some(enums::ThemeSettings::from(settings))
    };
    let mut raw: types::Theme = blank(&[
        &[0; 4],
        &number.to_le_bytes(),
        &[0; 8],
        &format!("theme{number}").to_bytes(),
        &emoji.to_owned().to_bytes(),
    ])?;
    raw.for_chat = true;
    raw.emoticon = Some(emoji.to_owned());
    let (day, night) = (enums::BaseTheme::Day, enums::BaseTheme::Night);
    raw.settings = Some(vec![
        settings(light, day, first, false, 40)?,
        settings(dark, night, first.saturating_add(1), true, -30)?,
    ]);
    Some(raw.into())
}

impl World {
    /// Рядок від того, хто керує.
    pub(super) fn scene_command(&mut self, command: &str, chat: i64, rest: &str) -> Option<()> {
        match command {
            // Людина ввійшла; строк — секунд.
            "online" => {
                let expires = now().saturating_add(rest.parse().unwrap_or(300));
                self.now_is(chat, types::UserStatusOnline { expires }.into())?;
                self.deliver_later(Some(chat));
            }
            // Пішла стільки секунд тому; «recently» — приховала, коли саме.
            "away" => {
                let status = match rest.parse::<i32>() {
                    Ok(ago) => types::UserStatusOffline {
                        was_online: now().saturating_sub(ago),
                    }
                    .into(),
                    Err(_) => types::UserStatusRecently { by_me: false }.into(),
                };
                self.now_is(chat, status)?;
            }
            "crowd" => {
                self.scenery.crowd.insert(chat, rest.parse().ok()?);
            }
            // Шпалери-фото в переліку: `<сторони>[:blur] <шлях>`. Мініатюра — поруч, у `<шлях>.x`.
            "wallpaper" => {
                let (sides, path) = rest.split_once(' ')?;
                let (sides, blur) = sides
                    .strip_suffix(":blur")
                    .map_or((sides, false), |sides| (sides, true));
                let file = self.files.wallpaper(sides, path)?;
                self.scenery.photos.push((file, blur));
            }
            // Співрозмовник сам змінив тему.
            "worn" => {
                self.scenery.worn.insert(chat, rest.to_owned());
                let id = self.redressed(chat, rest)?;
                self.letter(chat, id)?.out = false;
                self.push_last(chat, true);
            }
            // Співрозмовник поставив шпалери обом: їхній номер.
            "hung" => {
                let wall = self.wallpaper(rest.parse().ok()?)?;
                let hung = Hung { wall, theirs: true };
                let update = types::UpdatePeerWallpaper {
                    wallpaper_overridden: true,
                    peer: peer(chat),
                    wallpaper: Some(hung.wall.clone()),
                };
                self.scenery.hung.insert(chat, hung);
                self.push_updates(vec![update.into()]);
            }
            _ => return None,
        }
        Some(())
    }

    fn now_is(&mut self, user_id: i64, status: enums::UserStatus) -> Option<()> {
        self.chat(user_id)?;
        self.scenery.status.insert(user_id, status.clone());
        let update = types::UpdateUserStatus { user_id, status };
        self.push_updates(vec![update.into()]);
        Some(())
    }

    fn redressed(&mut self, chat: i64, emoticon: &str) -> Option<i32> {
        let emoticon = emoticon.to_owned();
        let action = types::MessageActionSetChatTheme {
            theme: types::ChatTheme { emoticon }.into(),
        };
        self.act(chat, 0, action.into())
    }

    fn wallpaper(&self, id: i64) -> Option<enums::WallPaper> {
        let mut all = self.wallpapers().into_iter();
        all.find(|wall| match wall {
            enums::WallPaper::Paper(wall) => wall.id == id,
            enums::WallPaper::NoFile(wall) => wall.id == id,
        })
    }

    fn wallpapers(&self) -> Vec<enums::WallPaper> {
        let photos = self.scenery.photos.iter().filter_map(|(file, blur)| {
            let mut settings: types::WallPaperSettings = blank(&[&[0; 4]])?;
            settings.blur = *blur;
            let wall = types::WallPaper {
                id: *file,
                creator: false,
                default: false,
                pattern: false,
                dark: false,
                access_hash: *file,
                slug: format!("wall{file}"),
                document: self.files.document(*file)?,
                settings: Some(settings.into()),
            };
            Some(wall.into())
        });
        let plain = PLAIN.iter().zip(PLAIN_WALLS..);
        let plain = plain.filter_map(|(colors, id)| paper(id, colors, false, 0));
        photos.chain(plain).collect()
    }

    pub(super) fn status(&self, user: i64) -> Option<enums::UserStatus> {
        self.scenery.status.get(&user).cloned()
    }

    pub(super) fn crowd(&self, chat: i64) -> Option<i32> {
        self.scenery.crowd.get(&chat).copied()
    }

    pub(super) fn dress_card(&self, full: &mut types::UserFull) {
        let emoticon = self.scenery.worn.get(&full.id).cloned();
        let emoticon = emoticon.filter(|emoji| !emoji.is_empty());
        full.theme = emoticon.map(|emoticon| types::ChatTheme { emoticon }.into());
        if let Some(hung) = self.scenery.hung.get(&full.id) {
            full.wallpaper = Some(hung.wall.clone());
            full.wallpaper_overridden = hung.theirs;
        }
    }

    /// Скільки згадок і чужих реакцій у цьому чаті власник ще не бачив.
    pub(super) fn stirred(&self, chat: i64) -> (i32, i32) {
        let own = |letter: &&Letter| letter.chat == chat && letter.mentioned && !letter.heard;
        let mentions = self.letters.iter().filter(own).count();
        let fresh = self.scenery.fresh.iter().filter(|(at, _)| *at == chat);
        let count = |count: usize| i32::try_from(count).unwrap_or(i32::MAX);
        (count(mentions), count(fresh.count()))
    }

    pub(super) fn scene(&mut self, body: &[u8]) -> Option<(&'static str, Answer)> {
        self.on("themes", body, |_, _: functions::account::GetChatThemes| {
            let themes = THEMES.into_iter().zip(1_i64..);
            let themes = themes.map(|((emoji, light, dark), n)| theme(n, emoji, light, dark));
            let themes = types::account::Themes {
                hash: 1,
                themes: themes.collect::<Option<_>>()?,
            };
            Some(enums::account::Themes::from(themes).to_bytes())
        })
        .or_else(|| {
            self.on(
                "walls",
                body,
                |world, _: functions::account::GetWallPapers| {
                    let wallpapers = world.wallpapers();
                    let papers = types::account::WallPapers {
                        hash: 1,
                        wallpapers,
                    };
                    Some(enums::account::WallPapers::Papers(papers).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "onlines",
                body,
                |world, r: functions::messages::GetOnlines| {
                    let onlines = world.crowd(number(&r.peer)?).unwrap_or(1);
                    let onlines = types::ChatOnlines { onlines };
                    Some(enums::ChatOnlines::from(onlines).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "wear",
                body,
                |world, r: functions::messages::SetChatTheme| {
                    let chat = number(&r.peer)?;
                    let emoji = match r.theme {
                        enums::InputChatTheme::Theme(theme) => theme.emoticon,
                        _ => String::new(),
                    };
                    say(&format!("wore {chat} {emoji}"));
                    world.scenery.worn.insert(chat, emoji.clone());
                    world.redressed(chat, &emoji)?;
                    let update = world.last_update(chat)?;
                    Some(world.updates(vec![update]).to_bytes())
                },
            )
        })
        .or_else(|| {
            self.on(
                "hang",
                body,
                |world, r: functions::messages::SetChatWallPaper| {
                    let chat = number(&r.peer)?;
                    let id = match r.wallpaper {
                        Some(enums::InputWallPaper::Paper(wall)) => wall.id,
                        Some(enums::InputWallPaper::NoFile(wall)) => wall.id,
                        _ => 0,
                    };
                    say(&format!("hung {chat} {id} {} {}", r.for_both, r.revert));
                    if id == 0 {
                        world.scenery.hung.remove(&chat);
                    } else {
                        let wall = world.wallpaper(id)?;
                        let theirs = false;
                        world.scenery.hung.insert(chat, Hung { wall, theirs });
                    }
                    Some(world.updates(Vec::new()).to_bytes())
                },
            )
        })
    }
}
