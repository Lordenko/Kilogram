import 'package:material_ui/material_ui.dart';

import 'src/app.dart';
import 'src/core/connect.dart';

Future<void> main(List<String> args) async =>
    runApp(KilogramApp(core: await connectCore(args)));
