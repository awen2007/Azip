#include "azip_menu_plugin.h"

#include <QAction>
#include <QFileInfo>
#include <QIcon>
#include <QProcess>
#include <QUrl>

using namespace Peony;
using namespace Azip;

namespace {

const QStringList kArchiveSuffixes = {
    QStringLiteral("zip"), QStringLiteral("7z"), QStringLiteral("rar"),
    QStringLiteral("tar"), QStringLiteral("gz"), QStringLiteral("tgz"),
    QStringLiteral("bz2"), QStringLiteral("tbz"), QStringLiteral("tbz2"),
    QStringLiteral("xz"), QStringLiteral("txz"), QStringLiteral("zst"),
    QStringLiteral("tzst"), QStringLiteral("jar"), QStringLiteral("ipa"),
    QStringLiteral("apk"), QStringLiteral("cbz"), QStringLiteral("001"),
};

bool isArchivePath(const QString &path) {
    const QString lower = path.toLower();
    for (const QString &suffix : kArchiveSuffixes) {
        if (lower.endsWith(QStringLiteral(".") + suffix)) {
            return true;
        }
    }
    return false;
}

QStringList localPathsFromUris(const QStringList &uris) {
    QStringList paths;
    for (const QString &uri : uris) {
        const QString local = QUrl(uri).toLocalFile();
        if (!local.isEmpty() && QFileInfo::exists(local) && !paths.contains(local)) {
            paths.append(local);
        }
    }
    return paths;
}

void launchAzip(const QString &flag, const QStringList &paths) {
    QStringList args;
    if (!flag.isEmpty()) {
        args.append(flag);
    }
    args.append(paths);
    QProcess::startDetached(QStringLiteral("/usr/bin/azip"), args);
}

} // namespace

AzipMenuPlugin::AzipMenuPlugin(QObject *parent)
    : QObject(parent)
{
}

const QIcon AzipMenuPlugin::icon() {
    const QString iconPath = QStringLiteral("/usr/share/icons/hicolor/128x128/apps/a-zip.png");
    if (QFileInfo::exists(iconPath)) {
        return QIcon(iconPath);
    }
    return QIcon::fromTheme(QStringLiteral("package-x-generic"));
}

QList<QAction *> AzipMenuPlugin::menuActions(Types types, const QString &uri,
                                              const QStringList &selectionUris) {
    QList<QAction *> actions;
    if (!m_enabled) {
        return actions;
    }
    if (!types.testFlag(MenuPluginInterface::DirectoryView) &&
        !types.testFlag(MenuPluginInterface::DesktopWindow)) {
        return actions;
    }

    const QStringList paths = localPathsFromUris(selectionUris);
    if (paths.isEmpty()) {
        Q_UNUSED(uri);
        return actions;
    }

    QStringList archives;
    for (const QString &path : paths) {
        if (isArchivePath(path)) {
            archives.append(path);
        }
    }

    const QIcon pluginIcon = icon();
    if (!archives.isEmpty()) {
        QAction *extractAction = new QAction(pluginIcon, QStringLiteral("用 AZip 解压"), nullptr);
        connect(extractAction, &QAction::triggered, [archives](bool) {
            launchAzip(QStringLiteral("--extract"), archives);
        });
        actions.append(extractAction);
    }

    QAction *compressAction = new QAction(pluginIcon, QStringLiteral("用 AZip 压缩…"), nullptr);
    connect(compressAction, &QAction::triggered, [paths](bool) {
        launchAzip(QStringLiteral("--compress"), paths);
    });
    actions.append(compressAction);

    return actions;
}
