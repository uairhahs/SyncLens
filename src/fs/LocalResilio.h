#pragma once

#include <QString>
#include <QUrl>

// Decides whether a WebUI URL is served by Resilio Sync running on this
// machine, so the folder paths it shows are paths on this file system.
//
// A loopback or local address is not enough on its own: an SSH tunnel, a
// container's published port or a socat forward also listen locally but
// lead to another machine. So the check also finds the process that owns
// the listening socket, through /proc, and requires it to be rslsync.
namespace LocalResilio
{
// True when url's host is this machine and the socket listening on its port
// belongs to an rslsync process. When false and reason is given, it says why.
bool isServedLocally(const QUrl &url, QString *reason = nullptr);
}
