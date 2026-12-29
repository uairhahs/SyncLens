#pragma once

#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>

// CXX-Qt has no binding for QIcon. The installed icon if there is one, else
// the copy in the binary.
inline void setWindowIcon()
{
    QGuiApplication::setWindowIcon(
        QIcon::fromTheme(QStringLiteral("synclens"), QIcon(QStringLiteral(":/icons/synclens.svg"))));
}
