import '../rust/api/studio.dart' as rust;
import 'core_client.dart';

/// Команди про медіа справжньому ядру.
class BridgeStudio implements StudioClient {
  const BridgeStudio();

  @override
  void setLoads(LoadRules rules) => rust.setLoads(
    rules: rust.LoadsInfo(
      people: _upTo(rules.people),
      groups: _upTo(rules.groups),
      channels: _upTo(rules.channels),
    ),
  );

  @override
  void showOrigin(int place) => rust.showOrigin(place: place);

  @override
  void editPicked(int place, PhotoChange? change) => rust.editPicked(
    place: place,
    edit: change == null
        ? null
        : rust.PhotoEdit(
            flip: change.flip,
            quarters: change.quarters,
            frame: rust.FrameInfo(
              left: change.frame.left.toInt(),
              top: change.frame.top.toInt(),
              width: change.frame.width.toInt(),
              height: change.frame.height.toInt(),
            ),
            ink: change.ink,
          ),
  );
}

rust.LoadsUpTo _upTo(LoadLimit limit) => switch (limit) {
  LoadLimit.nothing => rust.LoadsUpTo.nothing,
  LoadLimit.mib1 => rust.LoadsUpTo.mib1,
  LoadLimit.mib5 => rust.LoadsUpTo.mib5,
  LoadLimit.mib20 => rust.LoadsUpTo.mib20,
  LoadLimit.any => rust.LoadsUpTo.any,
};

LoadLimit _limit(rust.LoadsUpTo limit) => switch (limit) {
  rust.LoadsUpTo.nothing => LoadLimit.nothing,
  rust.LoadsUpTo.mib1 => LoadLimit.mib1,
  rust.LoadsUpTo.mib5 => LoadLimit.mib5,
  rust.LoadsUpTo.mib20 => LoadLimit.mib20,
  rust.LoadsUpTo.any => LoadLimit.any,
};

/// Новина з мосту.
StudioNews? studioNews(rust.StudioInfo info) {
  if (info.loads case final rust.LoadsInfo loads) {
    return LoadsChanged(
      LoadRules(
        people: _limit(loads.people),
        groups: _limit(loads.groups),
        channels: _limit(loads.channels),
      ),
    );
  }
  return null;
}
