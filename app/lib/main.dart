import 'package:material_ui/material_ui.dart';

import 'src/app.dart';
import 'src/core/connect.dart';

void main(List<String> args) => runApp(KilogramApp(core: connectCore(args)));
