import 'package:material_ui/material_ui.dart';

import '../chats/file_cache.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../system/system_settings.dart';
import '../widgets/screen_body.dart';
import 'chat_texts.dart';

String _kindText(AppLocalizations l10n, CacheKind kind) => switch (kind) {
  CacheKind.photos => l10n.storagePhotos,
  CacheKind.films => l10n.storageFilms,
  CacheKind.stickers => l10n.storageStickers,
  CacheKind.faces => l10n.storageFaces,
  CacheKind.other => l10n.storageOther,
};

String _limitText(AppLocalizations l10n, LoadLimit limit) => switch (limit) {
  LoadLimit.nothing => l10n.storageLoadsNothing,
  LoadLimit.any => l10n.storageLoadsAny,
  _ => l10n.storageLoadsUpTo(sizeText(l10n, limit.bytes)),
};

/// «Завантажені файли»: скільки місця займає кожен вид, скільки їм можна разом і як їх забути.
class StorageView extends StatefulWidget {
  const StorageView({
    required this.cache,
    required this.settings,
    required this.onBack,
    super.key,
  });

  final FileCache cache;
  final SystemSettings settings;
  final VoidCallback onBack;

  @override
  State<StorageView> createState() => _StorageViewState();
}

class _StorageViewState extends State<StorageView> {
  /// Чиє правило вибирають.
  LoadPlace? _place;

  @override
  void initState() {
    super.initState();
    widget.cache.ask();
  }

  Widget _loads(AppLocalizations l10n) {
    final SystemSettings settings = widget.settings;
    final LoadRules rules = settings.shownLoads;
    return SettingsSection(
      about: l10n.storageLoadsAbout,
      children: <Widget>[
        for (final LoadPlace place in LoadPlace.values) ...<Widget>[
          SettingsRow(
            label: switch (place) {
              LoadPlace.people => l10n.storageLoadsPeople,
              LoadPlace.groups => l10n.storageLoadsGroups,
              LoadPlace.channels => l10n.storageLoadsChannels,
            },
            value: _limitText(l10n, rules.of(place)),
            onTap: () =>
                setState(() => _place = _place == place ? null : place),
          ),
          if (_place == place)
            for (final LoadLimit limit in LoadLimit.values)
              Padding(
                padding: const EdgeInsets.only(left: 16),
                child: SettingsRow(
                  label: _limitText(l10n, limit),
                  selected: rules.of(place) == limit,
                  onTap: settings.loads == null
                      ? null
                      : () => settings.setLoads(rules.having(place, limit)),
                ),
              ),
        ],
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final FileCache cache = widget.cache;
    return ListenableBuilder(
      listenable: Listenable.merge(<Listenable>[cache, widget.settings]),
      builder: (BuildContext context, _) => ScreenBody(
        children: <Widget>[
          ScreenTitle(l10n.storageTitle),
          if (cache.isFull) ErrorNote(l10n.storageFull),
          SettingsSection(
            title: l10n.storageKinds,
            about: l10n.storageClearAbout,
            children: <Widget>[
              for (final CacheKind kind in CacheKind.values)
                SettingsRow(
                  label: _kindText(l10n, kind),
                  value: switch (cache.usedBy(kind)) {
                    final int used => sizeText(l10n, used),
                    null => l10n.chatLoading,
                  },
                  onTap: cache.isBusy || cache.usedBy(kind) == 0
                      ? null
                      : () => cache.clear(kind),
                ),
              Semantics(
                liveRegion: true,
                child: SettingsRow(
                  icon: AppIcon.clear,
                  label: l10n.storageClear,
                  value: switch (cache.used) {
                    final int used => sizeText(l10n, used),
                    null => l10n.chatLoading,
                  },
                  onTap: cache.isBusy || cache.used == 0 ? null : cache.clear,
                ),
              ),
            ],
          ),
          SettingsSection(
            title: l10n.storageLimit,
            about: l10n.storageLimitAbout,
            children: <Widget>[
              for (final CacheLimit limit in CacheLimit.values)
                SettingsRow(
                  label: limit == CacheLimit.whole
                      ? l10n.storageLimitWhole
                      : sizeText(l10n, limit.bytes),
                  selected: cache.limit == limit,
                  onTap: cache.isBusy ? null : () => cache.setLimit(limit),
                ),
            ],
          ),
          SettingsSection(
            about: l10n.storageAutoloadAbout,
            children: <Widget>[
              SwitchListTile(
                title: Text(l10n.storageAutoload),
                value: widget.settings.shownAutoload,
                onChanged: widget.settings.autoload == null
                    ? null
                    : (bool on) => widget.settings.setAutoload(on: on),
              ),
            ],
          ),
          // Вимкнене автозавантаження сильніше: правила тоді нічого не міняють, і чіпати їх нема чого.
          if (widget.settings.shownAutoload) _loads(l10n),
          OutlinedButton(
            onPressed: widget.onBack,
            child: Text(l10n.actionBack),
          ),
        ],
      ),
    );
  }
}
