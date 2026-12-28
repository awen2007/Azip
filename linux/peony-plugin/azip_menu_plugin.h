#ifndef AZIP_MENU_PLUGIN_H
#define AZIP_MENU_PLUGIN_H

#include "menu-plugin-iface.h"

namespace Azip {

class AzipMenuPlugin : public QObject, public Peony::MenuPluginInterface
{
    Q_OBJECT
    Q_PLUGIN_METADATA(IID MenuPluginInterface_iid FILE "plugin.json")
    Q_INTERFACES(Peony::MenuPluginInterface)

public:
    explicit AzipMenuPlugin(QObject *parent = nullptr);

    PluginType pluginType() override { return MenuPlugin; }
    const QString name() override { return QStringLiteral("azip-context-menu"); }
    const QString description() override { return QStringLiteral("AZip 压缩与解压"); }
    const QIcon icon() override;
    void setEnable(bool enable) override { m_enabled = enable; }
    bool isEnable() override { return m_enabled; }

    QString testPlugin() override { return QStringLiteral("AzipMenuPlugin"); }
    QList<QAction *> menuActions(Types types, const QString &uri,
                                 const QStringList &selectionUris) override;

private:
    bool m_enabled = true;
};

}

#endif // AZIP_MENU_PLUGIN_H
