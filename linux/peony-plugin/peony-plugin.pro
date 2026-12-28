QT += widgets
TEMPLATE = lib
TARGET = peony-menu-plugin-azip
CONFIG += plugin c++11

INCLUDEPATH += $$PWD/include

SOURCES += azip_menu_plugin.cpp
HEADERS += azip_menu_plugin.h

# 构建前由 scripts/build_peony_plugin.sh 生成 plugin.json
DISTFILES += plugin.json.in
