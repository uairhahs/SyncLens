#pragma once

#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>

// In C++ because QIcon has no Rust binding, and one would need more C++ than
// this. The installed icon if there is one, else the copy in the binary.
inline void prepareApplication()
{
    QGuiApplication::setQuitOnLastWindowClosed(false);
    QGuiApplication::setWindowIcon(
        QIcon::fromTheme(QStringLiteral("synclens"), QIcon(QStringLiteral(":/icons/synclens.svg"))));
}
