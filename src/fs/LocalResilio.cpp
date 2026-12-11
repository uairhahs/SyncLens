#include "LocalResilio.h"

#include <QDir>
#include <QFile>
#include <QHostAddress>
#include <QHostInfo>
#include <QList>
#include <QNetworkInterface>
#include <QtEndian>

#include <cstring>
#include <limits.h>
#include <unistd.h>

namespace
{

// Process names (from /proc/PID/comm) that are Resilio Sync. Every Linux
// build, including the Debian, Arch and Nix packages, runs as rslsync.
bool isResilioName(const QString &comm)
{
    return comm == QLatin1String("rslsync");
}

struct Listener
{
    QHostAddress address;
    quint64 inode = 0;
    uint uid = 0;
};

// /proc/net/tcp prints each 32-bit word of an address with %08X in host byte
// order: "0100007F" is 127.0.0.1 on a little-endian machine. Write the words
// back as memory bytes to get network order on any architecture.
QHostAddress parseProcAddress(const QString &hex)
{
    if (hex.size() != 8 && hex.size() != 32)
        return {};
    quint8 bytes[16] = {};
    for (int w = 0; w < hex.size() / 8; ++w)
    {
        bool ok = false;
        const quint32 word = hex.mid(w * 8, 8).toUInt(&ok, 16);
        if (!ok)
            return {};
        std::memcpy(bytes + w * 4, &word, 4);
    }
    if (hex.size() == 8)
        return QHostAddress(qFromBigEndian<quint32>(bytes));
    return QHostAddress(bytes);
}

// /proc files report a size of 0, so QFile::atEnd() is true at once: read
// them whole instead of line by line.
QList<QByteArray> procLines(const QString &path)
{
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return {};
    return f.readAll().split('\n');
}

QList<Listener> listenersOnPort(int port)
{
    QList<Listener> out;
    for (const char *table : {"/proc/net/tcp", "/proc/net/tcp6"})
    {
        const QList<QByteArray> lines = procLines(QString::fromLatin1(table));
        for (int i = 1; i < lines.size(); ++i) // line 0 is the header
        {
            const QStringList cols = QString::fromLatin1(lines[i])
                                         .split(QLatin1Char(' '), Qt::SkipEmptyParts);
            // sl local rem st tx:rx tr:when retrnsmt uid timeout inode
            if (cols.size() < 10 || cols[3] != QLatin1String("0A")) // 0A: LISTEN
                continue;
            const QStringList local = cols[1].split(QLatin1Char(':'));
            bool ok = false;
            if (local.size() != 2 || local[1].toInt(&ok, 16) != port || !ok)
                continue;
            Listener l;
            l.address = parseProcAddress(local[0]);
            l.uid = cols[7].toUInt();
            l.inode = cols[9].toULongLong();
            if (!l.address.isNull() && l.inode != 0)
                out.append(l);
        }
    }
    return out;
}

QString readTrimmed(const QString &path)
{
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly | QIODevice::Text))
        return {};
    return QString::fromLocal8Bit(f.readAll()).trimmed();
}

// Real uid from /proc/PID/status, or -1.
qint64 processUid(const QString &pid)
{
    const QList<QByteArray> lines = procLines(QStringLiteral("/proc/%1/status").arg(pid));
    for (const QByteArray &raw : lines)
    {
        const QString line = QString::fromLatin1(raw);
        if (line.startsWith(QLatin1String("Uid:")))
        {
            const QStringList parts = line.mid(4).split(QLatin1Char('\t'), Qt::SkipEmptyParts);
            return parts.isEmpty() ? -1 : parts.first().trimmed().toLongLong();
        }
    }
    return -1;
}

QStringList pidsOfUid(uint uid)
{
    QStringList out;
    const QStringList entries = QDir(QStringLiteral("/proc")).entryList(QDir::Dirs | QDir::NoDotAndDotDot);
    for (const QString &e : entries)
    {
        bool numeric = false;
        e.toUInt(&numeric);
        if (numeric && processUid(e) == qint64(uid))
            out.append(e);
    }
    return out;
}

// The process holding the socket with this inode, among pids. Only the
// file descriptors of our own user's processes are readable, so a socket
// owned by another user is not found here.
QString socketOwner(quint64 inode, const QStringList &pids)
{
    const QByteArray target = "socket:[" + QByteArray::number(inode) + "]";
    for (const QString &pid : pids)
    {
        const QString fdDir = QStringLiteral("/proc/%1/fd").arg(pid);
        const QStringList fds = QDir(fdDir).entryList(QDir::System | QDir::NoDotAndDotDot);
        for (const QString &fd : fds)
        {
            char buf[PATH_MAX];
            const QByteArray link = QFile::encodeName(fdDir + QLatin1Char('/') + fd);
            const ssize_t n = ::readlink(link.constData(), buf, sizeof(buf));
            if (n > 0 && QByteArray(buf, int(n)) == target)
                return pid;
        }
    }
    return {};
}

bool isThisMachine(const QString &host, QList<QHostAddress> *targets)
{
    const QList<QHostAddress> local = QNetworkInterface::allAddresses();
    QHostAddress literal;
    if (literal.setAddress(host))
    {
        if (literal == QHostAddress::AnyIPv4 || literal == QHostAddress::AnyIPv6)
        {
            *targets = {QHostAddress(QHostAddress::LocalHost), QHostAddress(QHostAddress::LocalHostIPv6)};
            return true;
        }
        if (!literal.isLoopback() && !local.contains(literal))
            return false;
        *targets = {literal};
        return true;
    }
    if (host.compare(QLatin1String("localhost"), Qt::CaseInsensitive) == 0 ||
        host.endsWith(QLatin1String(".localhost"), Qt::CaseInsensitive))
    {
        *targets = {QHostAddress(QHostAddress::LocalHost), QHostAddress(QHostAddress::LocalHostIPv6)};
        return true;
    }
    // This machine's own name. Other names are not resolved: a DNS lookup
    // would block, and a name that resolves here may not on the next network.
    if (host.compare(QHostInfo::localHostName(), Qt::CaseInsensitive) == 0)
    {
        *targets = local;
        return true;
    }
    return false;
}

bool listenerServes(const Listener &l, const QList<QHostAddress> &targets)
{
    if (l.address == QHostAddress::AnyIPv4)
    {
        for (const QHostAddress &t : targets)
            if (t.protocol() == QAbstractSocket::IPv4Protocol)
                return true;
        return false;
    }
    if (l.address == QHostAddress::AnyIPv6) // also takes IPv4 unless bindv6only
        return true;
    for (const QHostAddress &t : targets)
        if (l.address.isEqual(t, QHostAddress::ConvertV4MappedToIPv4))
            return true;
    return false;
}

} // namespace

bool LocalResilio::isServedLocally(const QUrl &url, QString *reason)
{
    auto fail = [reason](const QString &why)
    {
        if (reason)
            *reason = why;
        return false;
    };

    QList<QHostAddress> targets;
    if (!url.isValid() || !isThisMachine(url.host(), &targets))
        return fail(QStringLiteral("%1 is not this machine").arg(url.host()));

    const int port = url.port(url.scheme() == QLatin1String("https") ? 443 : 80);
    QList<Listener> listeners;
    for (const Listener &l : listenersOnPort(port))
        if (listenerServes(l, targets))
            listeners.append(l);
    if (listeners.isEmpty())
        return fail(QStringLiteral("nothing on this machine listens on port %1").arg(port));

    const uint myUid = ::getuid();
    QString why;
    for (const Listener &l : listeners)
    {
        const QStringList pids = pidsOfUid(l.uid);
        const QString owner = socketOwner(l.inode, pids);
        if (!owner.isEmpty())
        {
            const QString comm = readTrimmed(QStringLiteral("/proc/%1/comm").arg(owner));
            if (isResilioName(comm))
                return true;
            why = QStringLiteral("port %1 is served by %2 (pid %3), not Resilio Sync")
                      .arg(port)
                      .arg(comm, owner);
            continue;
        }
        // Another user's socket (a system-wide rslsync service, say): its
        // descriptors are unreadable, so accept it when that user runs
        // rslsync. Our own sockets are always readable, so a socket of ours
        // that was not found is not trusted.
        if (l.uid != myUid)
        {
            for (const QString &pid : pids)
                if (isResilioName(readTrimmed(QStringLiteral("/proc/%1/comm").arg(pid))))
                    return true;
            why = QStringLiteral("port %1 belongs to uid %2, which runs no rslsync").arg(port).arg(l.uid);
        }
        else if (why.isEmpty())
        {
            why = QStringLiteral("could not find the process listening on port %1").arg(port);
        }
    }
    return fail(why);
}
