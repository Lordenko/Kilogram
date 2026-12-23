// Згенеровано з crates/kg-theme/src/words.rs і designs/standard.json, руками не правити:
// `python3 scripts/design.py`.

/// Від чого залежить колір: ні від чого, від стану рядка, від того, чия бульбашка.
enum Vary { one, row, side }

/// Роль кольору.
enum ColorRole {
  /// background of panels, menus and dialogs
  windowBg(0, Vary.one),

  /// the same background under the pointer
  windowBgOver(1, Vary.one),

  /// the same background while pressed
  windowBgRipple(2, Vary.one),

  /// main text on window_bg
  windowFg(3, Vary.one),

  /// secondary text on window_bg
  windowSubFg(4, Vary.one),

  /// headings on window_bg
  windowBoldFg(5, Vary.one),

  /// filled highlights: switches, badges, progress
  accentBg(6, Vary.one),

  /// text and icons on accent_bg
  accentFg(7, Vary.one),

  /// links and text buttons on window_bg
  linkFg(8, Vary.one),

  /// thin lines between panes
  line(9, Vary.one),

  /// shadow under menus and floating buttons
  shadow(10, Vary.one),

  /// text about success on window_bg
  goodFg(11, Vary.one),

  /// destructive actions and errors on window_bg
  dangerFg(12, Vary.one),

  /// background of a destructive action under the pointer
  dangerBgOver(13, Vary.one),

  /// main button
  buttonBg(14, Vary.one),

  /// main button under the pointer
  buttonBgOver(15, Vary.one),

  /// text on the main button
  buttonFg(16, Vary.one),

  /// background of a text button under the pointer
  buttonLightBgOver(17, Vary.one),

  /// icons on window_bg
  iconFg(18, Vary.one),

  /// icons on window_bg under the pointer
  iconFgOver(19, Vary.one),

  /// text and icons that cannot be used now
  disabledFg(20, Vary.one),

  /// border of a text field
  inputLine(21, Vary.one),

  /// border of the focused text field
  inputLineActive(22, Vary.one),

  /// hint inside an empty text field
  placeholderFg(23, Vary.one),

  /// search field
  searchBg(24, Vary.one),

  /// focused search field
  searchBgActive(25, Vary.one),

  /// scroll bar
  scrollBar(26, Vary.one),

  /// frame around what the keyboard is on
  focus(27, Vary.one),

  /// badge of a secret chat
  secretFg(28, Vary.one),

  /// chat list row
  listBg(29, Vary.row),

  /// chat title
  listName(32, Vary.row),

  /// group, channel and bot icon before the title
  listIcon(35, Vary.row),

  /// last message
  listText(38, Vary.row),

  /// author of the last message, kind of media
  listService(41, Vary.row),

  /// time of the last message
  listDate(44, Vary.row),

  /// word Draft
  listDraft(47, Vary.row),

  /// ticks of a sent message
  listSent(50, Vary.row),

  /// clock of a message on its way
  listSending(53, Vary.row),

  /// unread counter
  listUnreadBg(56, Vary.row),

  /// unread counter of a muted chat, pin
  listUnreadMutedBg(59, Vary.row),

  /// number in the unread counter
  listUnreadFg(62, Vary.row),

  /// verified badge
  listVerifiedBg(65, Vary.row),

  /// tick inside the verified badge
  listVerifiedFg(68, Vary.row),

  /// scam and fake badge
  listScam(71, Vary.row),

  /// lock of a secret chat
  listSecret(74, Vary.row),

  /// dot of a person who is online
  listOnline(77, Vary.row),

  /// column of folders
  foldersBg(80, Vary.row),

  /// folder name
  foldersFg(83, Vary.row),

  /// folder icon
  foldersIcon(86, Vary.row),

  /// unread counter of a folder
  foldersBadgeBg(89, Vary.one),

  /// unread counter of a folder with muted chats only
  foldersBadgeMutedBg(90, Vary.one),

  /// number in the counter of a folder
  foldersBadgeFg(91, Vary.one),

  /// bar above the chat and above the chat list
  headerBg(92, Vary.one),

  /// chat title in the bar
  headerTitle(93, Vary.one),

  /// line under the title
  headerStatus(94, Vary.one),

  /// typing and online in that line
  headerStatusActive(95, Vary.one),

  /// chat background, top left corner of the gradient
  chatBg1(96, Vary.one),

  /// chat background, top right corner
  chatBg2(97, Vary.one),

  /// chat background, bottom right corner
  chatBg3(98, Vary.one),

  /// chat background, bottom left corner
  chatBg4(99, Vary.one),

  /// built-in line pattern over the gradient; transparent hides it
  chatPattern(100, Vary.one),

  /// pill with a date or an event over the chat background
  serviceBg(101, Vary.one),

  /// text in that pill
  serviceFg(102, Vary.one),

  /// strip above the first unread message
  unreadBarBg(103, Vary.one),

  /// text of that strip
  unreadBarFg(104, Vary.one),

  /// layer over a selected or highlighted message
  select(105, Vary.one),

  /// round button that scrolls to the end
  toEndBg(106, Vary.one),

  /// arrow in that button
  toEndFg(107, Vary.one),

  /// message bubble
  bubbleBg(108, Vary.side),

  /// thin shadow under the bubble
  bubbleShadow(110, Vary.side),

  /// message text
  bubbleText(112, Vary.side),

  /// links in the text
  bubbleLink(114, Vary.side),

  /// monospace text
  bubbleMono(116, Vary.side),

  /// forwarded from, quote title, file actions
  bubbleService(118, Vary.side),

  /// time, edited, file size
  bubbleDate(120, Vary.side),

  /// ticks and clock next to the time
  bubbleState(122, Vary.side),

  /// vertical line of a quote
  bubbleQuoteLine(124, Vary.side),

  /// round button of a file or a voice message
  bubbleFileBg(126, Vary.side),

  /// icon in that button
  bubbleFileFg(128, Vary.side),

  /// part of a voice message still to hear
  bubbleWave(130, Vary.side),

  /// part already heard
  bubbleWaveActive(132, Vary.side),

  /// reaction
  bubbleReactionBg(134, Vary.side),

  /// number of a reaction
  bubbleReactionFg(136, Vary.side),

  /// reaction with yours in it
  bubbleReactionMineBg(138, Vary.side),

  /// its number
  bubbleReactionMineFg(140, Vary.side),

  /// pill with time over a picture
  mediaBg(142, Vary.one),

  /// text in that pill
  mediaFg(143, Vary.one),

  /// button of a bot under its message
  keyboardBg(144, Vary.one),

  /// text of that button
  keyboardFg(145, Vary.one),

  /// name of a person in a group, colour 1 of 7
  peer1(146, Vary.one),

  /// colour 2
  peer2(147, Vary.one),

  /// colour 3
  peer3(148, Vary.one),

  /// colour 4
  peer4(149, Vary.one),

  /// colour 5
  peer5(150, Vary.one),

  /// colour 6
  peer6(151, Vary.one),

  /// colour 7
  peer7(152, Vary.one),

  /// avatar without a photo, colour 1 of 7, top
  avatar1(153, Vary.one),

  /// colour 2, top
  avatar2(154, Vary.one),

  /// colour 3, top
  avatar3(155, Vary.one),

  /// colour 4, top
  avatar4(156, Vary.one),

  /// colour 5, top
  avatar5(157, Vary.one),

  /// colour 6, top
  avatar6(158, Vary.one),

  /// colour 7, top
  avatar7(159, Vary.one),

  /// colour 1, bottom
  avatar1End(160, Vary.one),

  /// colour 2, bottom
  avatar2End(161, Vary.one),

  /// colour 3, bottom
  avatar3End(162, Vary.one),

  /// colour 4, bottom
  avatar4End(163, Vary.one),

  /// colour 5, bottom
  avatar5End(164, Vary.one),

  /// colour 6, bottom
  avatar6End(165, Vary.one),

  /// colour 7, bottom
  avatar7End(166, Vary.one),

  /// avatar of Saved messages, top
  avatarSaved(167, Vary.one),

  /// avatar of Saved messages, bottom
  avatarSavedEnd(168, Vary.one),

  /// avatar of the archive
  avatarArchive(169, Vary.one),

  /// letters in an avatar
  avatarFg(170, Vary.one),

  /// area with the message field
  composerBg(171, Vary.one),

  /// text in the message field
  composerFg(172, Vary.one),

  /// icons around the field
  composerIcon(173, Vary.one),

  /// the same icons under the pointer
  composerIconOver(174, Vary.one),

  /// send button
  composerSend(175, Vary.one),

  /// title of the message being answered or edited
  composerTitle(176, Vary.one),

  /// recording in progress
  composerRecord(177, Vary.one);

  const ColorRole(this.slot, this.vary);

  /// Перше місце в таблиці.
  final int slot;
  final Vary vary;
}

/// Кольорів у таблиці.
const int colorSlots = 178;

/// Роль тексту.
enum TextRole {
  /// text of panels, menus and settings
  body,

  /// title of a panel or a dialog
  title,

  /// heading of a group of settings
  section,

  /// notes under a setting
  small,

  /// text of a button
  button,

  /// chat title in the list
  listName,

  /// last message in the list
  listText,

  /// time in the list
  listDate,

  /// number in an unread counter
  badge,

  /// folder name
  folder,

  /// title above the chat
  headerTitle,

  /// line under that title
  headerStatus,

  /// message text
  message,

  /// author above a message in a group
  author,

  /// time of a message
  messageDate,

  /// dates and events between messages
  service,

  /// message field
  composer,

  /// monospace text
  mono,
}

/// Властивість компонента.
enum Metric {
  /// width of the chat list
  windowListWidth,

  /// the list and the chat stay side by side while the chat has this much
  windowChatMinWidth,

  /// width of the folder column
  windowFoldersWidth,

  /// height of the bars above the list and the chat
  windowHeaderHeight,

  /// shape of every avatar
  avatarShape,

  /// height of a chat list row
  listRowHeight,

  /// corner radius of the row background
  listRowRadius,

  /// gap between the row background and the edges of the list
  listRowInset,

  /// picture over the background gradient
  chatImage,

  /// how visible that picture is
  chatImageOpacity,

  /// corner radius of the date pill
  chatServiceRadius,

  /// widest bubble
  bubbleMaxWidth,

  /// corner radius
  bubbleRadius,

  /// corner radius next to another message of the same author
  bubbleRadiusJoined,

  /// small tail at the last message of a group
  bubbleTail,

  /// left and right padding
  bubblePaddingX,

  /// top and bottom padding
  bubblePaddingY,

  /// space above a message
  bubbleGap,

  /// space above the next message of the same author
  bubbleGapJoined,

  /// space between the bubble and the edge it is attached to
  bubbleMarginNear,

  /// least space on the other side
  bubbleMarginFar,

  /// avatar next to messages of a group
  bubbleAvatar,

  /// height of the empty message area
  composerMinHeight,

  /// the field scrolls after this height
  composerMaxHeight,

  /// corner radius of menus and dialogs
  menuRadius,

  /// height of a menu item
  menuItemHeight,

  /// corner radius of buttons
  buttonRadius,

  /// height of buttons
  buttonHeight,

  /// height of a settings row
  settingsRowHeight,

  /// left and right padding of settings
  settingsPaddingX,
}

/// Іконка: файл у `assets/icons/`.
enum AppIcon {
  menu('menu'),
  back('back'),
  close('close'),
  search('search'),
  more('more'),
  call('call'),
  videoCall('video_call'),
  down('down'),
  arrowRight('arrow_right'),
  lock('lock'),
  unlock('unlock'),
  calendar('calendar'),
  group('group'),
  channel('channel'),
  bot('bot'),
  forum('forum'),
  pinned('pinned'),
  muted('muted'),
  mention('mention'),
  reaction('reaction'),
  sent('sent'),
  received('received'),
  sending('sending'),
  verifiedStar('verified_star'),
  verifiedCheck('verified_check'),
  savedAvatar('saved_avatar'),
  topicArrow('topic_arrow'),
  views('views'),
  replies('replies'),
  bubblePin('bubble_pin'),
  bubbleTail('bubble_tail'),
  bubbleSent('bubble_sent'),
  bubbleReceived('bubble_received'),
  file('file'),
  fileDownload('file_download'),
  fileCancel('file_cancel'),
  play('play'),
  pause('pause'),
  attach('attach'),
  emoji('emoji'),
  send('send'),
  save('save'),
  recordVoice('record_voice'),
  recordRound('record_round'),
  composerReply('composer_reply'),
  composerEdit('composer_edit'),
  composerForward('composer_forward'),
  schedule('schedule'),
  scheduled('scheduled'),
  silent('silent'),
  silentOn('silent_on'),
  botKeyboard('bot_keyboard'),
  botCommand('bot_command'),
  timer('timer'),
  reply('reply'),
  edit('edit'),
  copy('copy'),
  link('link'),
  forward('forward'),
  delete('delete'),
  pin('pin'),
  unpin('unpin'),
  select('select'),
  download('download'),
  image('image'),
  info('info'),
  read('read'),
  unread('unread'),
  mute('mute'),
  unmute('unmute'),
  archive('archive'),
  unarchive('unarchive'),
  folderAdd('folder_add'),
  leave('leave'),
  block('block'),
  unblock('unblock'),
  report('report'),
  poll('poll'),
  translate('translate'),
  stickers('stickers'),
  gif('gif'),
  sound('sound'),
  soundOff('sound_off'),
  topics('topics'),
  discussion('discussion'),
  restart('restart'),
  add('add'),
  remove('remove'),
  ttl('ttl'),
  clear('clear'),
  showInChat('show_in_chat'),
  settings('settings'),
  saved('saved'),
  contacts('contacts'),
  groups('groups'),
  night('night'),
  palette('palette'),
  addAccount('add_account'),
  devices('devices'),
  permissions('permissions'),
  notifications('notifications'),
  network('network'),
  storage('storage'),
  twoStep('two_step'),
  twoStepOff('two_step_off'),
  qr('qr'),
  phone('phone'),
  fake('fake'),
  spoiler('spoiler'),
  fonts('fonts'),
  viewerNext('viewer_next'),
  viewerSave('viewer_save'),
  viewerMore('viewer_more'),
  viewerRotate('viewer_rotate'),
  fullscreen('fullscreen'),
  fullscreenExit('fullscreen_exit'),
  videoPlay('video_play'),
  playerPlay('player_play'),
  playerPause('player_pause'),
  playerClose('player_close'),
  playerSpeed('player_speed'),
  volume('volume'),
  volumeOff('volume_off'),
  folderAll('folder_all'),
  folderUnread('folder_unread'),
  folderUnmuted('folder_unmuted'),
  folderPrivate('folder_private'),
  folderGroup('folder_group'),
  folderChannel('folder_channel'),
  folderBot('folder_bot'),
  folderCustom('folder_custom'),
  folderSetup('folder_setup'),
  folderEdit('folder_edit'),
  folderFavorite('folder_favorite'),
  folderHome('folder_home'),
  folderWork('folder_work'),
  folderStudy('folder_study'),
  folderMoney('folder_money'),
  folderGame('folder_game'),
  folderSport('folder_sport'),
  folderTravel('folder_travel'),
  folderAirplane('folder_airplane'),
  folderBook('folder_book'),
  folderCat('folder_cat'),
  folderCrown('folder_crown'),
  folderFlower('folder_flower'),
  folderLight('folder_light'),
  folderLike('folder_like'),
  folderLove('folder_love'),
  folderMask('folder_mask'),
  folderNote('folder_note'),
  folderPalette('folder_palette'),
  folderParty('folder_party'),
  folderTrade('folder_trade');

  const AppIcon(this.file);
  final String file;
}

/// Дерево дизайну.
enum DesignScreen {
  /// whole window while the list and the chat are side by side; a narrow window shows one of them
  main,

  /// left pane
  list,

  /// bar above the chat list; it must have a button with open_menu
  listHeader,

  /// one row of the chat list; it must show title
  chatRow,

  /// right pane
  chat,

  /// bar above the open chat; it must show title
  chatHeader,

  /// inside of a message bubble
  bubble,

  /// row under the messages
  composer,
}

/// Поле тексту.
enum DesignField { account, title, time }

/// Умова показу.
enum DesignFlag {
  hasWarnings,
  isSecret,
  isGroup,
  isChannel,
  isBot,
  isSaved,
  isPinned,
  isMuted,
  isOpen,
  isOut,
  hasUnread,
  isNarrow,
}

/// Дія кнопки.
enum DesignAction { openMenu, openSecurity, lock, searchChat, attach, emoji }

/// Вузол дерева: спершу віджети формату, далі вбудовані.
enum DesignNode {
  /// children from left to right
  row(3),

  /// children from top to bottom
  column(3),

  /// children on top of each other, the last one is above
  stack(1),

  /// space around the child
  pad(4),

  /// fixed size of the child
  size(2),

  /// child at one side of the free space
  place(1),

  /// background under the child
  surface(4),

  /// empty space; with flex it takes all that is free
  gap(1),

  /// line 1 px thick across the row or the column
  line(1),

  /// text from the application
  text(5),

  /// built-in icon
  icon(3),

  /// picture of the design
  image(4),

  /// avatar of the chat
  avatar(1),

  /// icon button
  button(4),
  foldersColumn(0),
  listPane(0),
  chatPane(0),
  listHeader(0),
  notices(0),
  foldersStrip(0),
  chatList(0),
  searchField(0),
  linkState(0),
  secretBadge(0),
  peerBadges(0),
  kindIcon(0),
  preview(0),
  delivery(0),
  unread(0),
  pin(0),
  mute(0),
  chatHeader(0),
  strips(0),
  messages(0),
  composer(0),
  back(0),
  status(0),
  callButtons(0),
  chatMenu(0),
  author(0),
  forwarded(0),
  quote(0),
  content(0),
  reactions(0),
  messageField(0),
  sendButton(0);

  const DesignNode(this.cells);

  /// Скільки властивостей у вузла.
  final int cells;
}

/// Родини вбудованих шрифтів за номером.
const List<String> fontFamilies = ['Open Sans', 'Inter', 'Roboto'];

/// Стандартний дизайн, уже перевірений: порядок — crates/kg-theme/src/encode.rs.
const List<int> standardDesign = [
  -1,
  -921103,
  -1710619,
  -16777216,
  -6710887,
  -14540254,
  -12539933,
  -1,
  -15299891,
  402653184,
  1073741824,
  -11881398,
  -3060146,
  -204834,
  -12539933,
  -12999205,
  -1,
  -1838598,
  -6710887,
  -7697782,
  -3355444,
  -2039584,
  -13131298,
  -6710887,
  -921103,
  -1,
  1392508928,
  -13131298,
  -16739569,
  -1,
  -921103,
  -12476455,
  -14540254,
  -14540254,
  -1,
  -14540254,
  -14540254,
  -1,
  -6710887,
  -7237231,
  -1,
  -15299891,
  -15299891,
  -1,
  -6710887,
  -7237231,
  -1,
  -2274503,
  -2274503,
  -3743241,
  -10632110,
  -10962867,
  -1,
  -4079167,
  -4079167,
  -1711276033,
  -12539933,
  -12539933,
  -1,
  -4473925,
  -4473925,
  -3743241,
  -1,
  -1,
  -12476455,
  -12539933,
  -12539933,
  -1,
  -1,
  -1,
  -12476455,
  -2274503,
  -2274503,
  -3743241,
  -16739569,
  -16739569,
  -1,
  -11679456,
  -11679456,
  -1,
  -14075316,
  -14800072,
  -15261397,
  -7825498,
  -7825498,
  -10176006,
  -8154205,
  -8154205,
  -10570249,
  -10570249,
  -8154205,
  -1,
  -1,
  -14540254,
  -6710887,
  -15299891,
  -2368069,
  -9722489,
  -2762611,
  -7817084,
  -2147483648,
  2136046657,
  -1,
  -197638,
  -11301964,
  1278577876,
  -1,
  -6710887,
  -1,
  -1049122,
  695504546,
  490390342,
  -16777216,
  -16777216,
  -15299891,
  -15299891,
  -11635823,
  -12216218,
  -15299891,
  -12213459,
  -6247242,
  -9587354,
  -6246987,
  -11028404,
  -13131298,
  -10569644,
  -12539933,
  -10502553,
  -1,
  -1049122,
  -2826522,
  -4988236,
  -12539933,
  -10568346,
  437684941,
  524657453,
  -15299891,
  -12213459,
  -12539933,
  -10502553,
  -1,
  -1049122,
  1409286144,
  -1,
  2136046657,
  -1,
  -4178637,
  -3250405,
  -8043306,
  -11555539,
  -14051667,
  -15299891,
  -3325837,
  -31650,
  -83109,
  -4811527,
  -6631068,
  -10761245,
  -10702854,
  -30036,
  -2862522,
  -622282,
  -9674273,
  -12142013,
  -13264172,
  -12547377,
  -2534028,
  -10702854,
  -12547377,
  -4473925,
  -1,
  -1,
  -16777216,
  -6710887,
  -7697782,
  -12539933,
  -15299891,
  -3060146,
  -15261397,
  -14471620,
  -14405571,
  -657931,
  -9403239,
  -1447704,
  -11368255,
  -1,
  -9784333,
  1443104782,
  1073741824,
  -11167525,
  -1296062,
  1683565098,
  -13668699,
  -13338965,
  -1,
  -14865863,
  -9668477,
  -2302756,
  -12759460,
  -13550519,
  -10250549,
  -9602941,
  -14405827,
  -14405827,
  1409286143,
  -10250549,
  -8992646,
  -15261397,
  -14669002,
  -13938056,
  -657931,
  -1447447,
  -1,
  -657931,
  -1447447,
  -1,
  -8416860,
  -7232587,
  -1,
  -9192971,
  -9192971,
  -1,
  -7956824,
  -8088151,
  -1,
  -44451,
  -44451,
  -5649680,
  -9257731,
  -9257731,
  -1,
  -10191466,
  -10191466,
  -1711276033,
  -12549444,
  -12549444,
  -1,
  -12692374,
  -11708574,
  -8739894,
  -1,
  -1,
  -14003336,
  -9784333,
  -9784333,
  -1,
  -15261397,
  -15261397,
  -13938056,
  -44451,
  -44451,
  -5649680,
  -8992646,
  -8992646,
  -1,
  -10242305,
  -10242305,
  -1,
  -15854047,
  -14801101,
  -14340034,
  -9007970,
  -9007970,
  -10176006,
  -9007970,
  -9007970,
  -10570249,
  -10570249,
  -9007970,
  -1,
  -15261397,
  -657931,
  -9403239,
  -9784333,
  -15854047,
  -15854047,
  -15854047,
  -15854047,
  0,
  -719245248,
  -1,
  -15195085,
  -1,
  1278576084,
  -14865606,
  -5393222,
  -15194829,
  -13938056,
  7638690,
  0,
  -657931,
  -1774350,
  -9389323,
  -8140033,
  -10842953,
  -5320205,
  -9323782,
  -7288065,
  -9601137,
  -8541997,
  -9010293,
  -9715713,
  -12411941,
  -10110476,
  -12609840,
  -11756318,
  -1,
  -1,
  -12956319,
  -11829325,
  -11232041,
  -10308867,
  527086579,
  613468927,
  -9323782,
  -7288065,
  -12609840,
  -11756318,
  -1,
  -1,
  1409286144,
  -218103809,
  -719245248,
  -1,
  -302743,
  -351401,
  -4944910,
  -8003963,
  -10300189,
  -10109453,
  -43372,
  -31650,
  -83109,
  -4811527,
  -6631068,
  -10761245,
  -10702854,
  -30036,
  -2862522,
  -622282,
  -9674273,
  -12142013,
  -13264172,
  -12547377,
  -2534028,
  -10702854,
  -12547377,
  -12692374,
  -1,
  -15261397,
  -657931,
  -9668477,
  -2302756,
  -11368255,
  -9784333,
  -1296062,
  0,
  1300,
  400,
  1500,
  600,
  1300,
  600,
  1200,
  400,
  1300,
  600,
  1300,
  600,
  1300,
  400,
  1200,
  400,
  1100,
  700,
  1000,
  600,
  1300,
  600,
  1200,
  400,
  1300,
  400,
  1300,
  600,
  1100,
  400,
  1200,
  600,
  1300,
  400,
  1300,
  400,
  31000,
  38000,
  7200,
  5400,
  0,
  6200,
  0,
  0,
  -2147483648,
  100,
  1200,
  43000,
  1600,
  600,
  1,
  1100,
  800,
  600,
  200,
  1600,
  5600,
  3300,
  4600,
  22400,
  800,
  3200,
  400,
  3600,
  4000,
  2200,
  0,
  0,
  -2147483648,
  -2147483648,
  4,
  -2147483648,
  3,
  -2147483648,
  14,
  0,
  -2147483648,
  -2147483648,
  0,
  15,
  0,
  -2147483648,
  -2147483648,
  0,
  8,
  0,
  -2147483648,
  -2147483648,
  0,
  9,
  16,
  100,
  -2147483648,
  -2147483648,
  0,
  1,
  0,
  -2147483648,
  -2147483648,
  3,
  -2147483648,
  3,
  -2147483648,
  17,
  0,
  -2147483648,
  -2147483648,
  0,
  18,
  0,
  -2147483648,
  -2147483648,
  0,
  20,
  100,
  -2147483648,
  -2147483648,
  0,
  6,
  0,
  -2147483648,
  -2147483648,
  1,
  52,
  -2147483648,
  -2147483648,
  -2147483648,
  3,
  0,
  -2147483648,
  -2147483648,
  1,
  700,
  -2147483648,
  900,
  -2147483648,
  0,
  0,
  -2147483648,
  -2147483648,
  3,
  600,
  1,
  -2147483648,
  13,
  0,
  -2147483648,
  -2147483648,
  0,
  0,
  18,
  4000,
  4000,
  21,
  100,
  -2147483648,
  -2147483648,
  0,
  13,
  0,
  -2147483648,
  -2147483648,
  0,
  2,
  18,
  3600,
  4000,
  3,
  0,
  -2147483648,
  -2147483648,
  1,
  1000,
  800,
  1000,
  800,
  0,
  0,
  -2147483648,
  -2147483648,
  2,
  1200,
  1,
  -2147483648,
  12,
  0,
  -2147483648,
  -2147483648,
  0,
  4600,
  1,
  100,
  -2147483648,
  -2147483648,
  2,
  -2147483648,
  3,
  3,
  0,
  0,
  -2147483648,
  -2147483648,
  5,
  400,
  1,
  -2147483648,
  23,
  0,
  -2147483648,
  -2147483648,
  0,
  25,
  0,
  -2147483648,
  -2147483648,
  0,
  0,
  100,
  -2147483648,
  -2147483648,
  3,
  400,
  1,
  -2147483648,
  9,
  100,
  -2147483648,
  -2147483648,
  0,
  1,
  5,
  30,
  -2147483648,
  -2147483648,
  24,
  0,
  -2147483648,
  -2147483648,
  0,
  30,
  0,
  -2147483648,
  -2147483648,
  0,
  27,
  0,
  -2147483648,
  -2147483648,
  0,
  9,
  0,
  -2147483648,
  -2147483648,
  0,
  2,
  7,
  34,
  -2147483648,
  -2147483648,
  0,
  0,
  -2147483648,
  -2147483648,
  3,
  500,
  1,
  -2147483648,
  26,
  100,
  -2147483648,
  -2147483648,
  0,
  28,
  0,
  -2147483648,
  -2147483648,
  0,
  29,
  0,
  -2147483648,
  10,
  0,
  1,
  0,
  -2147483648,
  -2147483648,
  4,
  -2147483648,
  3,
  -2147483648,
  31,
  0,
  -2147483648,
  -2147483648,
  0,
  32,
  0,
  -2147483648,
  -2147483648,
  0,
  33,
  100,
  -2147483648,
  -2147483648,
  0,
  34,
  0,
  -2147483648,
  -2147483648,
  0,
  6,
  0,
  -2147483648,
  -2147483648,
  1,
  52,
  -2147483648,
  -2147483648,
  -2147483648,
  3,
  0,
  -2147483648,
  -2147483648,
  1,
  1700,
  -2147483648,
  800,
  -2147483648,
  0,
  0,
  -2147483648,
  -2147483648,
  5,
  -2147483648,
  1,
  -2147483648,
  35,
  0,
  -2147483648,
  -2147483648,
  0,
  1,
  100,
  -2147483648,
  -2147483648,
  2,
  200,
  0,
  1,
  0,
  0,
  -2147483648,
  -2147483648,
  3,
  400,
  1,
  -2147483648,
  23,
  0,
  -2147483648,
  -2147483648,
  0,
  9,
  100,
  -2147483648,
  -2147483648,
  0,
  1,
  10,
  53,
  -2147483648,
  -2147483648,
  24,
  0,
  -2147483648,
  -2147483648,
  0,
  36,
  0,
  -2147483648,
  -2147483648,
  0,
  13,
  0,
  -2147483648,
  -2147483648,
  0,
  3,
  18,
  4000,
  4000,
  37,
  0,
  -2147483648,
  -2147483648,
  0,
  38,
  0,
  -2147483648,
  -2147483648,
  0,
  1,
  0,
  -2147483648,
  -2147483648,
  5,
  300,
  0,
  -2147483648,
  39,
  0,
  -2147483648,
  -2147483648,
  0,
  40,
  0,
  -2147483648,
  -2147483648,
  0,
  41,
  0,
  -2147483648,
  -2147483648,
  0,
  42,
  0,
  -2147483648,
  -2147483648,
  0,
  43,
  0,
  -2147483648,
  -2147483648,
  0,
  0,
  0,
  -2147483648,
  -2147483648,
  4,
  -2147483648,
  2,
  -2147483648,
  13,
  0,
  -2147483648,
  -2147483648,
  0,
  4,
  116,
  4400,
  4600,
  44,
  100,
  -2147483648,
  -2147483648,
  0,
  13,
  0,
  -2147483648,
  -2147483648,
  0,
  5,
  116,
  4400,
  4600,
  45,
  0,
  -2147483648,
  -2147483648,
  0,
];
