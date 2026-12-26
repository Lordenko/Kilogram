# Kilogram design, format 1

Kilogram is an unofficial messenger client. Its look is a JSON file: colours, text sizes, component
sizes and the layout of the chat screens. You write that file.

## How to answer

- Answer with **one JSON code block** and nothing the reader needs outside it.
- Write only what differs from the standard design. Everything you leave out comes from it.
- Use only the names listed below. There are no expressions, no own texts, no addresses, no own fonts.
- A screen is replaced as a whole: if you change one, write its complete tree.
- Check the rules of the section "What gets a design rejected" before you answer.

```json
{
  "kilogram_design": 1,
  "name": "Name of the design",
  "base": "standard",
  "tokens": {
    "light": {"window_bg": "#ffffff"},
    "dark": {"window_bg": "#17212b"},
    "font": "open_sans",
    "text": {"message": {"size": 14, "weight": "regular"}}
  },
  "components": {"bubble": {"radius": 12}},
  "screens": {}
}
```

Every section except `kilogram_design` and `name` is optional. `base` is `standard` or `contrast`: the
second is made for people who see poorly.

## What gets a design rejected

- **Contrast.** Message text, chat titles, the message field and the name of the recipient: at least 4.5:1 with what is under them. Marks of a secret chat and of scam: at least 3:1. Everything else: at least 1.9:1, and below 4.5:1 for text or 3:1 for icons you get a warning. Text straight on a picture, an avatar or other text is rejected: put a `surface` between. A role you did not name is moved to a readable shade by itself; a pair you named is not.
- **Solid backgrounds.** These cannot be transparent, because nothing is under them: window_bg, header_bg, list_bg, folders_bg, composer_bg, bubble_bg, chat_bg_1, chat_bg_2, chat_bg_3, chat_bg_4.
- **Required parts** are visible in every state, exactly once, and nothing lies above them: in a `stack` they are inside the last child.
- **Room.** Everything fits: the chat list is as wide as `window.list_width`, a chat may be only 360 px wide and the window 400 px high. Gaps, paddings and the share by `flex` count. The standard `chat_row` fills its 62 px, so a lower `list.row_height` needs your own `chat_row` with a smaller avatar and paddings: see the example "Compact".
- **Unknown size.** A part marked "own size" takes what it needs: no `size` and no `flex` around it. A part marked "grows" needs `flex` along that direction.
- **Long text** in a row needs `flex`: 1.
- **Size of the file:** 256 KiB without pictures, 16 levels, 200 widgets on a screen, 1000 in the file.

## Colours: `tokens.light` and `tokens.dark`

A value is `#RRGGBB`, `#RRGGBBAA` or the name of another role. Roles with `_over` and `_active` are the same thing under the pointer and in the open row; `_in` and `_out` are messages of others and your own. In a layout such a role is written without the ending: `list_name`, `bubble_text`.

| Role | What it is | Light | Dark |
|---|---|---|---|
| `window_bg` | background of panels, menus and dialogs | #ffffff | #17212b |
| `window_bg_over` | the same background under the pointer | #f1f1f1 | #232e3c |
| `window_bg_ripple` | the same background while pressed | #e5e5e5 | #24303d |
| `window_fg` | main text on window_bg | #000000 | #f5f5f5 |
| `window_sub_fg` | secondary text on window_bg | #999999 | #708499 |
| `window_bold_fg` | headings on window_bg | #222222 | #e9e8e8 |
| `accent_bg` | filled highlights: switches, badges, progress | #40a7e3 | #5288c1 |
| `accent_fg` | text and icons on accent_bg | #ffffff | #ffffff |
| `link_fg` | links and text buttons on window_bg | #168acd | #6ab3f3 |
| `line` | thin lines between panes | #00000018 | #04080e56 |
| `shadow` | shadow under menus and floating buttons | #00000040 | #00000040 |
| `layer_bg` | shade over the window behind the main menu | #0000007f | #0000007f |
| `good_fg` | text about success on window_bg | #4ab44a | #5598db |
| `danger_fg` | destructive actions and errors on window_bg | #d14e4e | #ec3942 |
| `danger_bg_over` | background of a destructive action under the pointer | #fcdfde | #592a2a64 |
| `button_bg` | main button | #40a7e3 | #2f6ea5 |
| `button_bg_over` | main button under the pointer | #39a5db | #3476ab |
| `button_fg` | text on the main button | #ffffff | #ffffff |
| `button_light_bg_over` | background of a text button under the pointer | #e3f1fa | #1d2a39 |
| `icon_fg` | icons on window_bg | #999999 | #6c7883 |
| `icon_fg_over` | icons on window_bg under the pointer | #8a8a8a | #dcdcdc |
| `disabled_fg` | text and icons that cannot be used now | #cccccc | #3d4e5c |
| `input_line` | border of a text field | #e0e0e0 | #313c49 |
| `input_line_active` | border of the focused text field | #37a1de | #6396cb |
| `placeholder_fg` | hint inside an empty text field | #999999 | #6d7883 |
| `search_bg` | search field | #f1f1f1 | #242f3d |
| `search_bg_active` | focused search field | #ffffff | #242f3d |
| `scroll_bar` | scroll bar | #00000053 | #ffffff53 |
| `focus` | frame around what the keyboard is on | #37a1de | #6396cb |
| `secret_fg` | badge of a secret chat | #00930f | #76c87a |
| `list_bg` | chat list row | #ffffff | #17212b |
| `list_bg_over` |  | #f1f1f1 | #202b36 |
| `list_bg_active` |  | #419fd9 | #2b5278 |
| `list_name` | chat title | #222222 | #f5f5f5 |
| `list_name_over` |  | #222222 | #e9e9e9 |
| `list_name_active` |  | #ffffff | #ffffff |
| `list_icon` | group, channel and bot icon before the title | #222222 | #f5f5f5 |
| `list_icon_over` |  | #222222 | #e9e9e9 |
| `list_icon_active` |  | #ffffff | #ffffff |
| `list_text` | last message | #999999 | #7f91a4 |
| `list_text_over` |  | #919191 | #91a3b5 |
| `list_text_active` |  | #ffffff | #ffffff |
| `list_service` | author of the last message, kind of media | #168acd | #73b9f5 |
| `list_service_over` |  | #168acd | #73b9f5 |
| `list_service_active` |  | #ffffff | #ffffff |
| `list_date` | time of the last message | #999999 | #8696a8 |
| `list_date_over` |  | #919191 | #8495a9 |
| `list_date_active` |  | #ffffff | #ffffff |
| `list_draft` | word Draft | #dd4b39 | #ff525d |
| `list_draft_over` |  | #dd4b39 | #ff525d |
| `list_draft_active` |  | #c6e1f7 | #a9caf0 |
| `list_sent` | ticks of a sent message | #5dc452 | #72bcfd |
| `list_sent_over` |  | #58b84d | #72bcfd |
| `list_sent_active` |  | #ffffff | #ffffff |
| `list_sending` | clock of a message on its way | #c1c1c1 | #647d96 |
| `list_sending_over` |  | #c1c1c1 | #647d96 |
| `list_sending_active` |  | #ffffff99 | #ffffff99 |
| `list_unread_bg` | unread counter | #40a7e3 | #4082bc |
| `list_unread_bg_over` |  | #40a7e3 | #4082bc |
| `list_unread_bg_active` |  | #ffffff | #ffffff |
| `list_unread_muted_bg` | unread counter of a muted chat, pin | #bbbbbb | #3e546a |
| `list_unread_muted_bg_over` |  | #bbbbbb | #4d5762 |
| `list_unread_muted_bg_active` |  | #c6e1f7 | #7aa3ca |
| `list_unread_fg` | number in the unread counter | #ffffff | #ffffff |
| `list_unread_fg_over` |  | #ffffff | #ffffff |
| `list_unread_fg_active` |  | #419fd9 | #2a5378 |
| `list_verified_bg` | verified badge | #40a7e3 | #6ab3f3 |
| `list_verified_bg_over` |  | #40a7e3 | #6ab3f3 |
| `list_verified_bg_active` |  | #ffffff | #ffffff |
| `list_verified_fg` | tick inside the verified badge | #ffffff | #17212b |
| `list_verified_fg_over` |  | #ffffff | #17212b |
| `list_verified_fg_active` |  | #419fd9 | #2b5278 |
| `list_scam` | scam and fake badge | #dd4b39 | #ff525d |
| `list_scam_over` |  | #dd4b39 | #ff525d |
| `list_scam_active` |  | #c6e1f7 | #a9caf0 |
| `list_secret` | lock of a secret chat | #00930f | #76c87a |
| `list_secret_over` |  | #00930f | #76c87a |
| `list_secret_active` |  | #ffffff | #ffffff |
| `list_online` | dot of a person who is online | #4dc920 | #63b6ff |
| `list_online_over` |  | #4dc920 | #63b6ff |
| `list_online_active` |  | #ffffff | #ffffff |
| `folders_bg` | column of folders | #293a4c | #0e1621 |
| `folders_bg_over` |  | #1e2b38 | #1e2733 |
| `folders_bg_active` |  | #17212b | #25303e |
| `folders_fg` | folder name | #8897a6 | #768c9e |
| `folders_fg_over` |  | #8897a6 | #768c9e |
| `folders_fg_active` |  | #64b9fa | #64b9fa |
| `folders_icon` | folder icon | #8393a3 | #768c9e |
| `folders_icon_over` |  | #8393a3 | #768c9e |
| `folders_icon_active` |  | #5eb5f7 | #5eb5f7 |
| `folders_badge_bg` | unread counter of a folder | #5eb5f7 | #5eb5f7 |
| `folders_badge_muted_bg` | unread counter of a folder with muted chats only | #8393a3 | #768c9e |
| `folders_badge_fg` | number in the counter of a folder | #ffffff | #ffffff |
| `header_bg` | bar above the chat and above the chat list | #ffffff | #17212b |
| `header_title` | chat title in the bar | #222222 | #f5f5f5 |
| `header_status` | line under the title | #999999 | #708499 |
| `header_status_active` | typing and online in that line | #168acd | #6ab3f3 |
| `chat_bg_1` | chat background, top left corner of the gradient | #dbddbb | #0e1621 |
| `chat_bg_2` | chat background, top right corner | #6ba587 | #0e1621 |
| `chat_bg_3` | chat background, bottom right corner | #d5d88d | #0e1621 |
| `chat_bg_4` | chat background, bottom left corner | #88b884 | #0e1621 |
| `chat_pattern` | built-in line pattern over the gradient; transparent hides it | #00000080 | #00000000 |
| `service_bg` | pill with a date or an event over the chat background | #517c417f | #213040d5 |
| `service_fg` | text in that pill | #ffffff | #ffffff |
| `unread_bar_bg` | strip above the first unread message | #fcfbfa | #182433 |
| `unread_bar_fg` | text of that strip | #538bb4 | #ffffff |
| `select` | layer over a selected or highlighted message | #358cd44c | #3585d44c |
| `to_end_bg` | round button that scrolls to the end | #ffffff | #1d2b3a |
| `to_end_fg` | arrow in that button | #999999 | #adb4ba |
| `bubble_bg_in` | message bubble | #ffffff | #182533 |
| `bubble_bg_out` |  | #effdde | #2b5278 |
| `bubble_shadow_in` | thin shadow under the bubble | #748ea229 | #748ea200 |
| `bubble_shadow_out` |  | #3ac3461d | #00000000 |
| `bubble_text_in` | message text | #000000 | #f5f5f5 |
| `bubble_text_out` |  | #000000 | #e4ecf2 |
| `bubble_link_in` | links in the text | #168acd | #70baf5 |
| `bubble_link_out` |  | #168acd | #83caff |
| `bubble_mono_in` | monospace text | #4e7391 | #5a8cb7 |
| `bubble_mono_out` |  | #459866 | #aed1f3 |
| `bubble_service_in` | forwarded from, quote title, file actions | #168acd | #71bafa |
| `bubble_service_out` |  | #45a32d | #90caff |
| `bubble_date_in` | time, edited, file size | #a0acb6 | #6d7f8f |
| `bubble_date_out` |  | #6db566 | #7da8d3 |
| `bubble_state_in` | ticks and clock next to the time | #a0adb5 | #76838b |
| `bubble_state_out` |  | #57b84c | #6bbfff |
| `bubble_quote_line_in` | vertical line of a quote | #37a1de | #429bdb |
| `bubble_quote_line_out` |  | #5eb854 | #65b9f4 |
| `bubble_file_bg_in` | round button of a file or a voice message | #40a7e3 | #3f96d0 |
| `bubble_file_bg_out` |  | #5fbe67 | #4c9ce2 |
| `bubble_file_fg_in` | icon in that button | #ffffff | #ffffff |
| `bubble_file_fg_out` |  | #effdde | #ffffff |
| `bubble_wave_in` | part of a voice message still to hear | #d4dee6 | #3a4d61 |
| `bubble_wave_out` |  | #b3e2b4 | #4b7fb3 |
| `bubble_wave_active_in` | part already heard | #40a7e3 | #549cd7 |
| `bubble_wave_active_out` |  | #5ebd66 | #62b2fd |
| `bubble_reaction_bg_in` | reaction | #168acd1a | #6ab3f31f |
| `bubble_reaction_bg_out` |  | #45a32d1f | #90caff24 |
| `bubble_reaction_fg_in` | number of a reaction | #168acd | #71bafa |
| `bubble_reaction_fg_out` |  | #45a32d | #90caff |
| `bubble_reaction_mine_bg_in` | reaction with yours in it | #40a7e3 | #3f96d0 |
| `bubble_reaction_mine_bg_out` |  | #5fbe67 | #4c9ce2 |
| `bubble_reaction_mine_fg_in` | its number | #ffffff | #ffffff |
| `bubble_reaction_mine_fg_out` |  | #effdde | #ffffff |
| `media_bg` | pill with time over a picture | #00000054 | #00000054 |
| `media_fg` | text in that pill | #ffffff | #fffffff2 |
| `keyboard_bg` | button of a bot under its message | #517c417f | #213040d5 |
| `keyboard_fg` | text of that button | #ffffff | #ffffff |
| `peer_1` | name of a person in a group, colour 1 of 7 | #c03d33 | #fb6169 |
| `peer_2` | colour 2 | #ce671b | #faa357 |
| `peer_3` | colour 3 | #8544d6 | #b48bf2 |
| `peer_4` | colour 4 | #4fad2d | #85de85 |
| `peer_5` | colour 5 | #2996ad | #62d4e3 |
| `peer_6` | colour 6 | #168acd | #65bdf3 |
| `peer_7` | colour 7 | #cd4073 | #ff5694 |
| `avatar_1` | avatar without a photo, colour 1 of 7, top | #ff845e | #ff845e |
| `avatar_2` | colour 2, top | #febb5b | #febb5b |
| `avatar_3` | colour 3, top | #b694f9 | #b694f9 |
| `avatar_4` | colour 4, top | #9ad164 | #9ad164 |
| `avatar_5` | colour 5, top | #5bcbe3 | #5bcbe3 |
| `avatar_6` | colour 6, top | #5caffa | #5caffa |
| `avatar_7` | colour 7, top | #ff8aac | #ff8aac |
| `avatar_1_end` | colour 1, bottom | #d45246 | #d45246 |
| `avatar_2_end` | colour 2, bottom | #f68136 | #f68136 |
| `avatar_3_end` | colour 3, bottom | #6c61df | #6c61df |
| `avatar_4_end` | colour 4, bottom | #46ba43 | #46ba43 |
| `avatar_5_end` | colour 5, bottom | #359ad4 | #359ad4 |
| `avatar_6_end` | colour 6, bottom | #408acf | #408acf |
| `avatar_7_end` | colour 7, bottom | #d95574 | #d95574 |
| `avatar_saved` | avatar of Saved messages, top | #5caffa | #5caffa |
| `avatar_saved_end` | avatar of Saved messages, bottom | #408acf | #408acf |
| `avatar_archive` | avatar of the archive | #bbbbbb | #3e546a |
| `avatar_fg` | letters in an avatar | #ffffff | #ffffff |
| `composer_bg` | area with the message field | #ffffff | #17212b |
| `composer_fg` | text in the message field | #000000 | #f5f5f5 |
| `composer_to` | who gets the message, in the field and above the text | #707579 | #8393a3 |
| `composer_icon` | icons around the field | #999999 | #6c7883 |
| `composer_icon_over` | the same icons under the pointer | #8a8a8a | #dcdcdc |
| `composer_send` | send button | #40a7e3 | #5288c1 |
| `composer_title` | title of the message being answered or edited | #168acd | #6ab3f3 |
| `composer_record` | recording in progress | #d14e4e | #ec3942 |

## Texts: `tokens.font` and `tokens.text`

Fonts: `open_sans` (Open Sans), `inter` (Inter), `roboto` (Roboto). Weights: `regular`, `semibold`, `bold`.

| Role | What it is | Size | Weight |
|---|---|---|---|
| `body` | text of panels, menus and settings | 13, from 12 to 28 | regular |
| `title` | title of a panel or a dialog | 15, from 13 to 28 | semibold |
| `section` | heading of a group of settings | 13, from 12 to 28 | semibold |
| `small` | notes under a setting | 12, from 10 to 28 | regular |
| `button` | text of a button | 13, from 12 to 28 | semibold |
| `list_name` | chat title in the list | 13, from 12 to 28 | semibold |
| `list_text` | last message in the list | 13, from 11 to 28 | regular |
| `list_date` | time in the list | 12, from 10 to 28 | regular |
| `badge` | number in an unread counter | 11, from 9 to 28 | bold |
| `folder` | folder name | 10, from 9 to 28 | semibold |
| `header_title` | title above the chat | 13, from 12 to 28 | semibold |
| `header_status` | line under that title | 12, from 11 to 28 | regular |
| `message` | message text | 13, from 12 to 28 | regular |
| `author` | author above a message in a group | 13, from 12 to 28 | semibold |
| `message_date` | time of a message | 11, from 9 to 28 | regular |
| `service` | dates and events between messages | 12, from 11 to 28 | semibold |
| `composer` | message field | 13, from 12 to 28 | regular |
| `mono` | monospace text | 13, from 11 to 28 | regular |

## Sizes: `components`

Pixels, unless said otherwise.

| Component | Property | What it is | Values | Standard |
|---|---|---|---|---|
| `window` | `list_width` | width of the chat list | 260–540 | 310 |
| `window` | `chat_min_width` | the list and the chat stay side by side while the chat has this much | 380–600 | 380 |
| `window` | `folders_width` | width of the folder column | 48–120 | 72 |
| `window` | `header_height` | height of the bars above the list and the chat | 40–80 | 54 |
| `avatar` | `shape` | shape of every avatar | circle, rounded, square | circle |
| `list` | `row_height` | height of a chat list row | 44–100 | 62 |
| `list` | `row_radius` | corner radius of the row background | 0–24 | 0 |
| `list` | `row_inset` | gap between the row background and the edges of the list | 0–12 | 0 |
| `chat` | `image` | picture over the background gradient | name from `images` | none |
| `chat` | `image_opacity` | how visible that picture is | 0–1 | 1 |
| `chat` | `service_radius` | corner radius of the date pill | 0–20 | 12 |
| `bubble` | `max_width` | widest bubble | 240–900 | 430 |
| `bubble` | `radius` | corner radius | 0–24 | 16 |
| `bubble` | `radius_joined` | corner radius next to another message of the same author | 0–24 | 6 |
| `bubble` | `tail` | small tail at the last message of a group | true or false | true |
| `bubble` | `padding_x` | left and right padding | 4–24 | 11 |
| `bubble` | `padding_y` | top and bottom padding | 2–20 | 8 |
| `bubble` | `gap` | space above a message | 0–20 | 8 |
| `bubble` | `gap_joined` | space above the next message of the same author | 0–20 | 2 |
| `bubble` | `margin_near` | space between the bubble and the edge it is attached to | 0–60 | 16 |
| `bubble` | `margin_far` | least space on the other side | 0–200 | 56 |
| `bubble` | `avatar` | avatar next to messages of a group | 24–48 | 33 |
| `composer` | `min_height` | height of the empty message area | 36–80 | 46 |
| `composer` | `max_height` | the field scrolls after this height | 80–400 | 224 |
| `menu` | `radius` | corner radius of menus and dialogs | 0–20 | 8 |
| `menu` | `item_height` | height of a menu item | 28–56 | 32 |
| `button` | `radius` | corner radius of buttons | 0–24 | 4 |
| `button` | `height` | height of buttons | 32–56 | 36 |
| `settings` | `row_height` | height of a settings row | 36–72 | 40 |
| `settings` | `padding_x` | left and right padding of settings | 8–40 | 22 |

## Layout: `screens`

A screen is a tree. Every node is an object with `type`; a node with one child has `child`, a node with many has `children`. Any node may also have:

- `flex` — share of the free space in a row or a column; text there must have it: 0–10
- `show_if` — show only while this is true: condition of the screen
- `hide_if` — hide while this is true: condition of the screen

| Widget | Inside | What it is | Properties |
|---|---|---|---|
| `row` | `children` | children from left to right | `gap` (0–64), `align` (start, center, end, stretch), `justify` (start, center, end, between) |
| `column` | `children` | children from top to bottom | `gap` (0–64), `align` (start, center, end, stretch), `justify` (start, center, end, between) |
| `stack` | `children` | children on top of each other, the last one is above | `at` (top_left, top, top_right, left, center, right, bottom_left, bottom, bottom_right) |
| `pad` | `child` | space around the child | `left` (0–64), `top` (0–64), `right` (0–64), `bottom` (0–64) |
| `size` | `child` | fixed size of the child | `width` (0–600), `height` (0–200) |
| `place` | `child` | child at one side of the free space | `at` (top_left, top, top_right, left, center, right, bottom_left, bottom, bottom_right) |
| `surface` | `child` | background under the child | `color` (colour role), `radius` (0–40), `border` (colour role), `image` (name from `images`) |
| `gap` | nothing | empty space; with flex it takes all that is free | `size` (0–64) |
| `line` | nothing | line 1 px thick across the row or the column | `color`* (colour role) |
| `text` | nothing | text from the application | `field`* (text of the screen), `style`* (text role), `color`* (colour role), `lines` (1–3), `align` (start, center, end) |
| `icon` | nothing | built-in icon | `name`* (icon), `color`* (colour role), `size` (8–48) |
| `image` | nothing | picture of the design | `name`* (name from `images`), `width`* (8–600), `height`* (8–200), `radius` (0–40) |
| `avatar` | nothing | avatar of the chat | `size`* (16–96) |
| `button` | nothing | icon button | `action`* (button of the screen), `color`* (colour role), `width` (28–72), `height` (28–72) |

A property with * is required. Icons: menu, back, close, search, more, call, video_call, down, arrow_right, calendar, group, channel, bot, forum, pinned, muted, mention, reaction, sent, received, sending, saved_avatar, topic_arrow, views, replies, bubble_pin, bubble_tail, bubble_sent, bubble_received, file, file_download, file_cancel, play, pause, attach, emoji, send, save, record_voice, record_round, composer_reply, composer_edit, composer_forward, schedule, scheduled, silent, silent_on, bot_keyboard, bot_command, timer, reply, edit, copy, link, forward, delete, pin, unpin, select, download, image, info, read, unread, mute, unmute, archive, unarchive, folder_add, leave, block, unblock, report, poll, translate, stickers, gif, sound, sound_off, topics, discussion, restart, add, remove, ttl, clear, show_in_chat, settings, saved, contacts, groups, night, palette, add_account, devices, permissions, notifications, network, storage, two_step, two_step_off, qr, phone, fake, spoiler, fonts, viewer_next, viewer_save, viewer_more, viewer_rotate, photo_flip, photo_undo, fullscreen, fullscreen_exit, video_play, player_play, player_pause, player_close, player_previous, player_next, player_speed, volume, volume_off, folder_all, folder_unread, folder_unmuted, folder_private, folder_group, folder_channel, folder_bot, folder_custom, folder_setup, folder_edit, folder_favorite, folder_home, folder_work, folder_study, folder_money, folder_game, folder_sport, folder_travel, folder_airplane, folder_book, folder_cat, folder_crown, folder_flower, folder_light, folder_like, folder_love, folder_mask, folder_note, folder_palette, folder_party, folder_trade.

### Screens and their parts

A part is a node with only `type` and the common properties: what is inside it draws the application.

#### `main` — whole window while the list and the chat are side by side; a narrow window shows one of them

Lies on `window_bg`.

- `folders_column` — column of folders; hidden when there are none; grows in height
- `list_pane` **required** — chat list with its bar; grows in height
- `chat_pane` **required** — open chat; it takes all that is free; grows both ways

#### `list` — left pane

Lies on `window_bg`.

- `list_header` **required** — bar above the list, see the screen `list_header`; grows in width; own size in height
- `notices` **required** — warnings about security; empty most of the time; grows in width; own size in height
- `folders_strip` — folders in one line above the list; grows in width
- `chat_list` **required** — the list itself; grows both ways

#### `list_header` — bar above the chat list; it must have a button with open_menu

Lies on `header_bg`.

- `search_field` — search in chats; grows in width
- `link_state` — line about a lost connection; empty while connected; grows in width
- text `account` — name of the account
- button `open_menu` **required** — main menu: account, settings, security
- button `open_security` — Security screen
- button `lock` **required** — lock the application
- conditions: `has_warnings` (the Security screen has something to say)

#### `chat_row` — one row of the chat list; it must show title

Lies on `list_bg`.

- `secret_badge` **required** — lock of a secret chat; empty in other chats
- `peer_badges` **required** — scam, fake and verified; empty most of the time
- `kind_icon` — icon of a group, a channel or a bot; a secret chat has none
- `preview` — last message with its author, or the draft; grows in width
- `delivery` — ticks of your last message
- `unread` — counter of unread messages
- `pin` — pin, when there is nothing unread
- `mute` — icon of a muted chat
- text `title` **required** — chat title
- text `time` — time or date of the last message
- conditions: `is_secret` (secret chat), `is_group` (group), `is_channel` (channel), `is_bot` (bot), `is_saved` (Saved messages), `is_pinned` (pinned), `is_muted` (muted), `is_open` (this chat is open now), `is_out` (the last message is yours), `has_unread` (there are unread messages)

#### `chat` — right pane

Lies on `window_bg`.

- `chat_header` **required** — bar above the chat, see the screen `chat_header`; grows in width; own size in height
- `strips` **required** — pinned message, sponsored message, bot manager, call; grows in width; own size in height
- `messages` **required** — messages; they take all that is free; grows both ways
- `composer` **required** — message field with its panels, see the screen `composer`; grows in width; own size in height

#### `chat_header` — bar above the open chat; it must show title

Lies on `header_bg`.

- `back` **required** — way back to the list in a narrow window; empty in a wide one
- `secret_badge` **required** — lock of a secret chat; empty in other chats
- `peer_badges` **required** — scam, fake and verified; empty most of the time
- `status` — members, last seen, typing; timer of a secret chat; grows in width
- `call_buttons` — voice and video call, when the person can be called
- `chat_menu` **required** — other actions with the chat
- text `title` **required** — chat title
- button `search_chat` — search in this chat
- conditions: `is_secret` (secret chat), `is_group` (group), `is_channel` (channel), `is_narrow` (the window shows the chat alone)

#### `bubble` — inside of a message bubble

Lies on `bubble_bg`.

- `author` — author of a message in a group; grows in width; own size in height
- `forwarded` — where the message was forwarded from; grows in width; own size in height
- `quote` — message this one answers; grows in width; own size in height
- `content` **required** — text, picture or file with time and ticks; grows in width; own size in height
- `reactions` — reactions; grows in width; own size in height
- conditions: `is_out` (your message), `is_group` (the chat is a group)

#### `composer` — row under the messages

Lies on `composer_bg`.

- `message_field` **required** — message field; it says who gets the message; grows in width
- `send_button` **required** — send, save or record
- button `attach` — send a file
- button `emoji` — emoji, stickers and GIF
- conditions: `is_secret` (secret chat), `is_channel` (channel)

## Pictures: `images`

Optional, and most designs need none: a picture is written into the file itself. `images` is an object: the key is a name of a-z, 0-9 and _, the value is a PNG or JPEG as base64, never an address. Put that name where a "name from `images`" is expected. At most 8 pictures, 730 KiB and 6553600 pixels together, a side up to 2560. Use one only if you can write its real bytes: `"images": {"paper": "iVBORw0KGgo…"}`.

### The standard layout

```json
{
    "main": {"type": "row", "align": "stretch", "children": [
      {"type": "folders_column"},
      {"type": "list_pane"},
      {"type": "line", "color": "line"},
      {"type": "chat_pane", "flex": 1}
    ]},
    "list": {"type": "column", "align": "stretch", "children": [
      {"type": "list_header"},
      {"type": "folders_strip"},
      {"type": "notices"},
      {"type": "chat_list", "flex": 1}
    ]},
    "list_header": {"type": "pad", "left": 7, "right": 9, "child":
      {"type": "row", "gap": 6, "align": "center", "children": [
        {"type": "button", "action": "open_menu", "color": "icon_fg", "width": 40, "height": 40},
        {"type": "search_field", "flex": 1},
        {"type": "button", "action": "lock", "color": "icon_fg", "width": 36, "height": 40}
      ]}
    },
    "chat_row": {"type": "pad", "left": 10, "right": 10, "top": 8, "bottom": 8, "child":
      {"type": "row", "gap": 12, "align": "center", "children": [
        {"type": "avatar", "size": 46},
        {"type": "pad", "flex": 1, "top": 2, "bottom": 2, "child": {"type": "column", "align": "stretch", "justify": "between", "children": [
          {"type": "row", "gap": 4, "align": "center", "children": [
            {"type": "secret_badge"},
            {"type": "kind_icon"},
            {"type": "row", "flex": 1, "gap": 4, "align": "center", "children": [
              {"type": "text", "field": "title", "style": "list_name", "color": "list_name", "flex": 1},
              {"type": "peer_badges"},
              {"type": "mute"}
            ]},
            {"type": "delivery"},
            {"type": "text", "field": "time", "style": "list_date", "color": "list_date"}
          ]},
          {"type": "row", "gap": 5, "align": "center", "children": [
            {"type": "preview", "flex": 1},
            {"type": "unread"},
            {"type": "pin", "hide_if": "has_unread"}
          ]}
        ]}}
      ]}
    },
    "chat": {"type": "column", "align": "stretch", "children": [
      {"type": "chat_header"},
      {"type": "line", "color": "line"},
      {"type": "strips"},
      {"type": "messages", "flex": 1},
      {"type": "composer"}
    ]},
    "chat_header": {"type": "pad", "left": 14, "right": 8, "child":
      {"type": "row", "align": "center", "children": [
        {"type": "back"},
        {"type": "avatar", "size": 34},
        {"type": "gap", "size": 10},
        {"type": "column", "flex": 1, "align": "start", "justify": "center", "gap": 2, "children": [
          {"type": "row", "gap": 4, "align": "center", "children": [
            {"type": "secret_badge"},
            {"type": "text", "field": "title", "style": "header_title", "color": "header_title", "flex": 1},
            {"type": "peer_badges"}
          ]},
          {"type": "status"}
        ]},
        {"type": "button", "action": "search_chat", "color": "icon_fg", "width": 40, "height": 40},
        {"type": "call_buttons"},
        {"type": "chat_menu"}
      ]}
    },
    "bubble": {"type": "column", "align": "start", "gap": 3, "children": [
      {"type": "author"},
      {"type": "forwarded"},
      {"type": "quote"},
      {"type": "content"},
      {"type": "reactions"}
    ]},
    "composer": {"type": "row", "align": "end", "children": [
      {"type": "button", "action": "attach", "color": "composer_icon", "width": 44, "height": 46},
      {"type": "message_field", "flex": 1},
      {"type": "button", "action": "emoji", "color": "composer_icon", "width": 44, "height": 46},
      {"type": "send_button"}
    ]}
  }
```

## Examples

Colours only: a warm light theme and a dark one without pure black:

```json
{
  "kilogram_design": 1,
  "name": "Sand",
  "base": "standard",
  "tokens": {
    "light": {
      "window_bg": "#fbf7f0",
      "window_bg_over": "#f1eadf",
      "window_bg_ripple": "#e6dccd",
      "window_fg": "#2b2620",
      "window_sub_fg": "#7a6f61",
      "window_bold_fg": "#2b2620",
      "accent_bg": "#a8552f",
      "accent_fg": "#ffffff",
      "link_fg": "#984a26",
      "icon_fg": "#8a7d6c",
      "search_bg": "#f1eadf",
      "list_name": "#2b2620",
      "list_bg_active": "#a8552f",
      "header_status": "#7a6f61",
      "chat_bg_1": "#efe3cf",
      "chat_bg_2": "#e6d3b6",
      "chat_bg_3": "#eadcc4",
      "chat_bg_4": "#dfc9a8",
      "chat_pattern": "#7a5a3014",
      "service_bg": "#6b4f34b0",
      "bubble_bg_out": "#f6dfc6",
      "bubble_link_in": "#984a26",
      "bubble_link_out": "#8a3f1d",
      "bubble_service_in": "#984a26",
      "bubble_service_out": "#8a3f1d",
      "bubble_date_in": "#7a6f61",
      "bubble_date_out": "#7a5a3a",
      "bubble_mono_out": "#5d6b2c",
      "bubble_file_bg_out": "#a8552f",
      "bubble_file_fg_out": "#ffffff",
      "composer_to": "#6a5f52",
      "placeholder_fg": "#75695b",
      "good_fg": "#4d7a34",
      "danger_fg": "#b83a32",
      "focus": "#a8552f",
      "list_sent": "#6f8f3a",
      "list_text": "#6f6557",
      "list_text_over": "#6f6557",
      "list_date": "#7a6f61",
      "list_date_over": "#75695b",
      "list_unread_muted_bg": "#8f8271",
      "list_draft": "#b83a32",
      "list_draft_over": "#b83a32"
    },
    "dark": {
      "window_bg": "#231f1b",
      "window_bg_over": "#2f2a25",
      "window_bg_ripple": "#3a342d",
      "window_fg": "#f2ebe1",
      "window_sub_fg": "#a99d8d",
      "window_bold_fg": "#f2ebe1",
      "accent_bg": "#b0572f",
      "accent_fg": "#ffffff",
      "link_fg": "#e59a6f",
      "icon_fg": "#a99d8d",
      "search_bg": "#2f2a25",
      "list_name": "#f2ebe1",
      "list_bg_active": "#8a4727",
      "header_status": "#a99d8d",
      "chat_bg_1": "#1a1714",
      "chat_bg_2": "#1d1915",
      "chat_bg_3": "#1a1714",
      "chat_bg_4": "#171411",
      "service_bg": "#3a342dd5",
      "bubble_bg_in": "#2c2722",
      "bubble_bg_out": "#5a3522",
      "bubble_link_in": "#e59a6f",
      "bubble_link_out": "#f3bd9d",
      "bubble_service_in": "#e59a6f",
      "bubble_service_out": "#f3bd9d",
      "bubble_date_in": "#a99d8d",
      "bubble_date_out": "#d2ab93",
      "bubble_mono_in": "#c3b27a",
      "composer_to": "#a99d8d",
      "placeholder_fg": "#a99d8d",
      "list_unread_bg": "#b0572f",
      "danger_fg": "#f2676d"
    },
    "text": {"message": {"size": 14}}
  },
  "components": {
    "bubble": {"radius": 12, "radius_joined": 4}
  }
}
```

Layout: a dense chat list, square avatars, buttons of the message field on one side:

```json
{
  "kilogram_design": 1,
  "name": "Compact",
  "base": "standard",
  "components": {
    "avatar": {"shape": "rounded"},
    "list": {"row_height": 44, "row_radius": 8, "row_inset": 4},
    "bubble": {"radius": 6, "radius_joined": 2, "tail": false}
  },
  "screens": {
    "chat_row": {"type": "pad", "left": 8, "right": 8, "child":
      {"type": "row", "gap": 8, "align": "center", "children": [
        {"type": "avatar", "size": 32},
        {"type": "column", "flex": 1, "align": "stretch", "justify": "center", "children": [
          {"type": "row", "gap": 4, "align": "center", "children": [
            {"type": "secret_badge"},
            {"type": "text", "field": "title", "style": "list_name", "color": "list_name", "flex": 1},
            {"type": "peer_badges"},
            {"type": "text", "field": "time", "style": "list_date", "color": "list_date"}
          ]},
          {"type": "row", "gap": 4, "align": "center", "children": [
            {"type": "preview", "flex": 1},
            {"type": "delivery"},
            {"type": "unread"},
            {"type": "pin", "hide_if": "has_unread"}
          ]}
        ]}
      ]}
    },
    "composer": {"type": "row", "align": "end", "children": [
      {"type": "size", "width": 12, "child": {"type": "gap"}},
      {"type": "message_field", "flex": 1},
      {"type": "button", "action": "attach", "color": "composer_icon", "width": 40, "height": 46},
      {"type": "button", "action": "emoji", "color": "composer_icon", "width": 40, "height": 46},
      {"type": "send_button"}
    ]}
  }
}
```

## Before you answer

1. Both themes are there: `light` and `dark` are changed together, or the untouched one still fits.
2. Text on every background you changed is readable: check `*_fg`, `*_text`, `*_name`, `*_title`.
3. Every screen you rewrote has all its required parts, each exactly once.
4. The answer is one JSON code block.
