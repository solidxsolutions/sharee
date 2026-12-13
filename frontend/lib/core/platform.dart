// What differs between the Windows and the Android app.

import 'dart:io' show Platform;

import 'package:flutter/widgets.dart';

/// Running on Android. Tests set it to try the phone's wording and sizes.
bool onAndroid = Platform.isAndroid;

/// "this PC" or "this phone".
String get thisDevice => onAndroid ? 'this phone' : 'this PC';

/// Too narrow for the sidebar: a phone held upright.
bool isNarrow(BuildContext context) => MediaQuery.sizeOf(context).width < 640;

/// Space left and right of a page.
double pageInset(BuildContext context) => isNarrow(context) ? 16 : 24;

/// Buttons are bigger where they are touched instead of clicked.
double touch(double size) => onAndroid ? size + 8 : size;
