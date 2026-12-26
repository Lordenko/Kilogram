import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// «Збережене» за чатами, звідки воно, і за тегами.
class Hoard extends ChangeNotifier {
  Hoard(this._core, this.row) {
    _core.reach.showSaved(on: true);
  }

  final CoreClient _core;

  /// Рядок самого «Збереженого».
  final ChatRow row;

  SavedChanged list = const SavedChanged(loading: true);

  void apply(SavedChanged news) {
    list = news;
    notifyListeners();
  }

  @override
  void dispose() {
    // Інакше ядро й далі складало б список, якого ніхто не бачить.
    _core.reach.showSaved(on: false);
    super.dispose();
  }
}
