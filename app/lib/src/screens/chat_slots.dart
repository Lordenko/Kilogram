import 'package:flutter/widgets.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import 'ad_view.dart';
import 'duty_actions.dart';
import 'duty_strips.dart';
import 'music_bar.dart';
import 'pinned_strip.dart';
import 'record_panel.dart';
import 'stock_actions.dart';
import 'stock_panel.dart';

/// Місця чату, які наповнюють інші частини застосунку: свій віджет — у своєму файлі, тут — рядок.
/// Порядок і саме місце тримає екран чату (`ARCHITECTURE.md` §9.3).
///
/// `null` від слота — показувати нічого.
typedef ChatSlot = Widget? Function(BuildContext context, OpenChat chat);

/// Смуги між шапкою й повідомленнями, згори вниз: бот-керівник, попередження про
/// шахрая, закріплене, спонсорське.
const List<ChatSlot> chatStrips = <ChatSlot>[
  managerStrip,
  riskStrip,
  pinnedStrip,
  adStrip,
];

/// Панелі над полем, згори вниз.
const List<ChatSlot> composerPanels = <ChatSlot>[
  playNotice,
  startPanel,
  recordPanel,
  stockPanel,
];

/// Що стоїть на місці «надіслати», поки надсилати нічого: запис голосового.
const ChatSlot composerIdle = recordButton;

/// Пункт меню повідомлення.
typedef MessageAction = ({
  AppIcon icon,
  String label,
  VoidCallback run,
  bool danger,
});

/// Пункти меню від інших частин — перед «Видалити».
typedef MessageActions = Iterable<MessageAction> Function(
  BuildContext context,
  OpenChat chat,
  Message message,
);

const List<MessageActions> messageActions = <MessageActions>[
  voiceActions,
  musicActions,
  stockActions,
  dutyActions,
];
