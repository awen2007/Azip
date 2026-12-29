#include <QAction>
#include <QApplication>
#include <QDebug>
#include <QPluginLoader>
#include "menu-plugin-iface.h"

int main(int argc, char **argv)
{
    qputenv("QT_QPA_PLATFORM", QByteArrayLiteral("offscreen"));
    QApplication app(argc, argv);
    if (argc < 2) {
        qFatal("usage: test_loader <plugin.so>");
    }

    QPluginLoader loader(QString::fromLocal8Bit(argv[1]));
    qInfo() << "metaData:" << loader.metaData();
    if (loader.metaData().value("MetaData").toObject().value("version").toString() != QStringLiteral("3.2.2")) {
        qCritical() << "unexpected MetaData.version";
        return 1;
    }
    if (!loader.load()) {
        qCritical() << "load failed:" << loader.errorString();
        return 2;
    }
    QObject *obj = loader.instance();
    auto *plugin = dynamic_cast<Peony::MenuPluginInterface *>(obj);
    if (!plugin) {
        qCritical() << "cast to MenuPluginInterface failed";
        return 3;
    }
    qInfo() << "plugin name:" << plugin->name() << "type:" << plugin->pluginType();

    auto archiveActions = plugin->menuActions(
        Peony::MenuPluginInterface::DirectoryView,
        QStringLiteral("file:///tmp"),
        QStringList{QStringLiteral("file:///tmp/a.zip"), QStringLiteral("file:///tmp/readme.txt")});
    qInfo() << "archive selection actions:" << archiveActions.count();
    for (QAction *a : archiveActions) qInfo() << " -" << a->text();
    if (archiveActions.count() != 2) return 4;

    auto folderActions = plugin->menuActions(
        Peony::MenuPluginInterface::DirectoryView,
        QStringLiteral("file:///tmp"),
        QStringList{QStringLiteral("file:///tmp/mydir")});
    qInfo() << "folder selection actions:" << folderActions.count();
    if (folderActions.count() != 1) return 5;

    auto desktopActions = plugin->menuActions(
        Peony::MenuPluginInterface::DesktopWindow,
        QStringLiteral("file:///root/Desktop"),
        QStringList{QStringLiteral("file:///tmp/b.7z")});
    qInfo() << "desktop selection actions:" << desktopActions.count();
    if (desktopActions.count() != 2) return 6;

    qInfo() << "ALL PLUGIN LOADER CHECKS PASSED";
    return 0;
}
