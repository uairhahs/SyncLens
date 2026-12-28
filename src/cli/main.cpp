// synclensctl: command-line access to a Resilio Sync instance through the
// WebUI's API, using the instances and credentials saved by SyncLens.

#include "api/ResilioClient.h"
#include "settings/CredentialStore.h"
#include "settings/SettingsManager.h"

#include <QCommandLineParser>
#include <QCoreApplication>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QHostAddress>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkReply>
#include <QRegularExpression>
#include <QTextStream>

#include <algorithm>
#include <cstdio>

namespace
{

QTextStream out(stdout);
QTextStream err(stderr);

int fail(const QString &message)
{
    err << "synclensctl: " << message << Qt::endl;
    return 1;
}

struct Target
{
    QString url;
    QString username;
    QString password;
    // The saved instance this is, if any (also when --url names its URL).
    QString instanceId;
    QString instanceName;
    // Where the password came from: "saved", "SYNCLENS_PASSWORD",
    // "--password-file", or empty when there is none.
    QString loginSource;
};

// True when two WebUI URLs are on the same server (scheme and host), so a
// login saved for one may be sent to the other. The port may differ: that
// is the same Resilio after a change of WebUI port.
bool sameHost(const QString &a, const QString &b)
{
    const QUrl x = ResilioClient::guiUrl(a);
    const QUrl y = ResilioClient::guiUrl(b);
    return x.scheme() == y.scheme() && x.host().compare(y.host(), Qt::CaseInsensitive) == 0;
}

// The login SyncLens saved for an instance URL. It is keyed by the URL as
// typed, usually ending in /gui/.
Credential savedLogin(const QString &url)
{
    Credential saved = CredentialStore::load(url);
    if (!saved.valid)
        saved = CredentialStore::load(ResilioClient::guiUrl(url).toString());
    return saved;
}

// Finds a saved instance by id or name. An id match wins; a name must match
// exactly one instance.
bool findInstance(const SettingsManager &settings, const QString &want, InstanceConfig *found,
                  QString *error)
{
    QList<InstanceConfig> byName;
    for (const InstanceConfig &cfg : settings.instances())
    {
        if (cfg.id == want)
        {
            *found = cfg;
            return true;
        }
        if (cfg.name.compare(want, Qt::CaseInsensitive) == 0)
            byName.append(cfg);
    }
    if (byName.size() == 1)
    {
        *found = byName.first();
        return true;
    }
    *error = byName.isEmpty()
                 ? QStringLiteral("no SyncLens instance named \"%1\" (see `instances`)").arg(want)
                 : QStringLiteral("%1 SyncLens instances are named \"%2\"; use the id from `instances`")
                       .arg(byName.size())
                       .arg(want);
    return false;
}

// Picks the instance from --instance (name or id), else SyncLens's default
// one. --url replaces its URL; with --instance as well, that instance's login
// goes along, but only to the same host. The password comes from
// SYNCLENS_PASSWORD, --password-file or the keyring entry SyncLens saved for
// the instance and user, in that order.
bool resolveTarget(const QCommandLineParser &p, Target *t, QString *error)
{
    SettingsManager settings;
    InstanceConfig inst;
    const bool byUrl = p.isSet("url");
    if (!byUrl || p.isSet("instance"))
    {
        const QString want = p.isSet("instance") ? p.value("instance")
                                                 : settings.defaultInstanceId();
        if (!findInstance(settings, want, &inst, error))
            return false;
        t->instanceId = inst.id;
        t->instanceName = inst.name;
    }

    QString loginUrl = inst.url; // where the saved login, if any, is kept
    if (!byUrl)
    {
        t->url = inst.url;
    }
    else
    {
        t->url = p.value("url");
        if (!t->instanceId.isEmpty() && !sameHost(inst.url, t->url))
        {
            *error = QStringLiteral("%1 is not on the same host as instance \"%2\" (%3), so its "
                                    "saved login is not sent there; drop --instance and pass --user")
                         .arg(t->url, inst.name, inst.url);
            return false;
        }
        if (t->instanceId.isEmpty())
        {
            // A saved instance at this URL lends its name and login.
            loginUrl = t->url;
            const QUrl gui = ResilioClient::guiUrl(t->url);
            for (const InstanceConfig &cfg : settings.instances())
                if (ResilioClient::guiUrl(cfg.url) == gui)
                {
                    t->instanceId = cfg.id;
                    t->instanceName = cfg.name;
                    loginUrl = cfg.url;
                    break;
                }
        }
    }

    const Credential saved = savedLogin(loginUrl);
    t->username = p.isSet("user") ? p.value("user")
                : saved.username.isEmpty() ? qEnvironmentVariable("SYNCLENS_USER")
                                           : saved.username;
    if (!qEnvironmentVariable("SYNCLENS_PASSWORD").isEmpty())
    {
        t->password = qEnvironmentVariable("SYNCLENS_PASSWORD");
        t->loginSource = QStringLiteral("SYNCLENS_PASSWORD");
    }
    else if (p.isSet("password-file"))
    {
        QFile f(p.value("password-file"));
        if (!f.open(QIODevice::ReadOnly))
        {
            *error = QStringLiteral("cannot read %1: %2").arg(f.fileName(), f.errorString());
            return false;
        }
        t->password = QString::fromUtf8(f.readAll()).trimmed();
        t->loginSource = QStringLiteral("--password-file");
    }
    else if (saved.valid && t->username == saved.username)
    {
        t->password = saved.password;
        t->loginSource = QStringLiteral("saved");
    }
    return true;
}

void printJson(const QJsonDocument &doc)
{
    out << doc.toJson(QJsonDocument::Indented);
    out.flush();
}

// raw ACTION [KEY=VALUE ...]: any action, reply printed as JSON.
int cmdRaw(ResilioClient &client, const QStringList &args)
{
    if (args.isEmpty())
        return fail(QStringLiteral("raw needs an action, e.g. raw getsyncfolders"));
    QUrlQuery params;
    for (const QString &kv : args.mid(1))
    {
        const qsizetype eq = kv.indexOf('=');
        if (eq < 1)
            return fail(QStringLiteral("expected KEY=VALUE, got \"%1\"").arg(kv));
        params.addQueryItem(kv.left(eq), kv.mid(eq + 1));
    }
    QString error;
    const QJsonDocument doc = client.call(args.first(), params, &error);
    if (doc.isNull())
        return fail(error);
    printJson(doc);
    return 0;
}

// ---- table output ----------------------------------------------------------

void printTable(const QList<QStringList> &rows)
{
    if (rows.isEmpty())
        return;
    QList<qsizetype> width(rows.first().size(), 0);
    for (const QStringList &row : rows)
        for (qsizetype c = 0; c < row.size(); ++c)
            width[c] = qMax(width[c], row[c].size());
    for (const QStringList &row : rows)
    {
        QString line;
        for (qsizetype c = 0; c < row.size(); ++c)
            line += c + 1 < row.size() ? row[c].leftJustified(width[c] + 2) : row[c];
        while (line.endsWith(' '))
            line.chop(1);
        out << line << '\n';
    }
    out.flush();
}

QString humanSize(double bytes)
{
    static const char *units[] = {"B", "K", "M", "G", "T"};
    int u = 0;
    while (bytes >= 1024 && u < 4)
    {
        bytes /= 1024;
        ++u;
    }
    return u == 0 ? QString::number(bytes, 'f', 0) + units[u]
                  : QString::number(bytes, 'f', 1) + units[u];
}

// Epoch seconds as "2026-11-30 14:05 (1d ago)"; 0 or missing is "never".
QString when(qint64 epoch)
{
    if (epoch <= 0)
        return QStringLiteral("never");
    const QDateTime t = QDateTime::fromSecsSinceEpoch(epoch);
    const qint64 secs = t.secsTo(QDateTime::currentDateTime());
    QString ago;
    if (secs < 3600)
        ago = QStringLiteral("%1m ago").arg(qMax<qint64>(secs / 60, 0));
    else if (secs < 86400)
        ago = QStringLiteral("%1h ago").arg(secs / 3600);
    else
        ago = QStringLiteral("%1d ago").arg(secs / 86400);
    return t.toString(QStringLiteral("yyyy-MM-dd HH:mm")) + " (" + ago + ")";
}

// ---- folder data -----------------------------------------------------------

// A folder without a path is shared with this identity but not connected here.
bool isConnected(const QJsonObject &f)
{
    return f.contains(QStringLiteral("path"));
}

qint64 peerLastSeen(const QJsonObject &peer)
{
    if (peer.value("isonline").toBool())
        return QDateTime::currentSecsSinceEpoch();
    return qMax(peer.value("lastseentime").toInteger(),
                peer.value("lastreceivedtime").toInteger());
}

QString folderState(const QJsonObject &f)
{
    if (!isConnected(f))
        return QStringLiteral("available");
    if (f.value("error").toInt() != 0)
        return QStringLiteral("error");
    if (f.value("paused").toBool())
        return QStringLiteral("paused");
    if (f.value("indexing").toBool())
        return QStringLiteral("indexing");
    const int down = f.value("down_status").toInt(100);
    return down < 100 ? QStringLiteral("syncing %1%").arg(down) : QStringLiteral("synced");
}

bool fetchFolders(ResilioClient &client, QJsonArray *folders, QString *error)
{
    QUrlQuery params;
    params.addQueryItem(QStringLiteral("discovery"), QStringLiteral("1"));
    const QJsonDocument doc = client.call(QStringLiteral("getsyncfolders"), params, error);
    if (doc.isNull())
        return false;
    *folders = doc.object().value("folders").toArray();
    return true;
}

// Finds one folder by id, path or name (case-insensitive).
bool findFolder(const QJsonArray &folders, const QString &key, QJsonObject *found,
                QString *error)
{
    QList<QJsonObject> matches;
    for (const QJsonValue &v : folders)
    {
        const QJsonObject f = v.toObject();
        if (f.value("folderid").toString() == key || f.value("path").toString() == key)
        {
            *found = f;
            return true;
        }
        if (f.value("name").toString().compare(key, Qt::CaseInsensitive) == 0)
            matches.append(f);
    }
    if (matches.size() == 1)
    {
        *found = matches.first();
        return true;
    }
    *error = matches.isEmpty()
                 ? QStringLiteral("no folder \"%1\"").arg(key)
                 : QStringLiteral("%1 folders are named \"%2\"; use the id from `folders`")
                       .arg(matches.size())
                       .arg(key);
    return false;
}

// ---- explaining a failed call ------------------------------------------------

bool isLocalHost(const QString &host)
{
    return host.compare(QStringLiteral("localhost"), Qt::CaseInsensitive) == 0 ||
           QHostAddress(host).isLoopback();
}

// The WebUI URLs of the Resilio Sync processes on this computer, from the
// --config file each was started with (Resilio's default when there is none).
// Best effort: a process or config this user cannot read is skipped.
QStringList localWebUis()
{
    QStringList urls;
    const QStringList entries = QDir(QStringLiteral("/proc")).entryList(QDir::Dirs | QDir::NoDotAndDotDot);
    for (const QString &pid : entries)
    {
        bool numeric = false;
        pid.toLongLong(&numeric);
        if (!numeric)
            continue;
        QFile comm(QStringLiteral("/proc/%1/comm").arg(pid));
        if (!comm.open(QIODevice::ReadOnly) || comm.readAll().trimmed() != "rslsync")
            continue;
        QFile cmdline(QStringLiteral("/proc/%1/cmdline").arg(pid));
        if (!cmdline.open(QIODevice::ReadOnly))
            continue;
        const QList<QByteArray> args = cmdline.readAll().split('\0');
        QString config;
        for (qsizetype i = 0; i < args.size(); ++i)
        {
            if (args[i] == "--config" && i + 1 < args.size())
                config = QString::fromLocal8Bit(args[i + 1]);
            else if (args[i].startsWith("--config="))
                config = QString::fromLocal8Bit(args[i].mid(9));
        }

        QString listen = QStringLiteral("127.0.0.1:8888");
        bool https = false;
        if (!config.isEmpty())
        {
            QFile f(config);
            if (!f.open(QIODevice::ReadOnly))
                continue;
            const QJsonObject webui = QJsonDocument::fromJson(f.readAll()).object().value("webui").toObject();
            if (webui.contains("listen"))
                listen = webui.value("listen").toString();
            https = webui.value("force_https").toBool();
        }
        const qsizetype colon = listen.lastIndexOf(':');
        if (colon < 0)
            continue;
        QString host = listen.left(colon);
        const QString port = listen.mid(colon + 1);
        if (host.isEmpty() || host == "0.0.0.0" || host == "::" || host == "[::]")
            host = QStringLiteral("127.0.0.1");
        else if (host.contains(':') && !host.startsWith('['))
            host = '[' + host + ']';
        const QString url = QStringLiteral("%1://%2:%3/gui/").arg(https ? "https" : "http", host, port);
        if (!urls.contains(url))
            urls.append(url);
    }
    return urls;
}

QString shellQuote(const QString &s)
{
    static const QRegularExpression plain(QStringLiteral("^[A-Za-z0-9_.:/@-]+$"));
    return plain.match(s).hasMatch() ? s : '\'' + QString(s).replace('\'', "'\\''") + '\'';
}

// After a failed call, says which instance and URL it went to and, for a
// refused connection or login, what is likely wrong and how to fix it.
void explainFailure(const ResilioClient &client, const Target &t)
{
    const int status = client.lastHttpStatus();
    const QNetworkReply::NetworkError netError = client.lastNetworkError();
    if (netError == QNetworkReply::NoError || (status != 0 && status != 401))
        return;

    const QString gui = ResilioClient::guiUrl(t.url).toString();
    err << "  instance: "
        << (t.instanceName.isEmpty() ? QStringLiteral("none") : '"' + t.instanceName + '"')
        << " at " << gui << '\n';

    if (status == 401)
    {
        if (t.loginSource == QStringLiteral("saved"))
        {
            err << "  Its saved login was refused. Log in again in SyncLens, or pass --user with\n"
                   "  SYNCLENS_PASSWORD or --password-file.\n";
        }
        else if (!t.loginSource.isEmpty())
        {
            err << "  The password from " << t.loginSource << " was refused for user \""
                << t.username << "\".\n";
        }
        else
        {
            QList<InstanceConfig> lenders;
            SettingsManager settings;
            for (const InstanceConfig &cfg : settings.instances())
                if (cfg.id != t.instanceId && sameHost(cfg.url, t.url) && savedLogin(cfg.url).valid)
                    lenders.append(cfg);
            err << "  There is no saved login for this URL";
            for (const InstanceConfig &cfg : std::as_const(lenders))
                err << ".\n  Instance \"" << cfg.name << "\" (" << cfg.url
                    << ") on the same host has one; to use it here, add\n    --instance "
                    << shellQuote(cfg.name);
            if (!lenders.isEmpty())
                err << '\n';
            else
                err << ". Pass --user with SYNCLENS_PASSWORD or --password-file,\n"
                       "  or log in once in SyncLens.\n";
        }
    }
    else if (isLocalHost(QUrl(gui).host()) &&
             (netError == QNetworkReply::ConnectionRefusedError ||
              netError == QNetworkReply::HostNotFoundError))
    {
        QStringList found = localWebUis();
        found.removeAll(gui);
        if (found.isEmpty())
        {
            err << "  No other Resilio Sync WebUI found on this computer (no rslsync process this\n"
                   "  user can read). Is Resilio Sync running?\n";
        }
        else
        {
            err << "  Resilio Sync on this computer serves its WebUI at " << found.join(", ") << ".\n";
            if (!t.instanceName.isEmpty())
                err << "  To point the instance there:\n    synclensctl instances set-url "
                    << shellQuote(t.instanceName) << ' ' << found.first() << '\n';
            else
                err << "  Pass --url " << found.first() << " instead.\n";
        }
    }
    err.flush();
}

// ---- instances ---------------------------------------------------------------

int cmdListInstances()
{
    SettingsManager settings;
    const QString def = settings.defaultInstanceId();
    QList<QStringList> rows = {{"", "NAME", "URL", "LOGIN", "ID"}};
    for (const InstanceConfig &cfg : settings.instances())
        rows.append({cfg.id == def ? QStringLiteral("*") : QString(), cfg.name, cfg.url,
                     savedLogin(cfg.url).valid ? QStringLiteral("saved") : QStringLiteral("none"),
                     cfg.id});
    printTable(rows);
    return 0;
}

// instances set-url NAME URL: moves an instance to a new WebUI URL, and its
// saved login with it when the new URL is on the same host. Then checks it.
int cmdSetUrl(const QStringList &args)
{
    if (args.size() != 2)
        return fail(QStringLiteral("instances set-url needs an instance (name or id) and a URL"));
    SettingsManager settings;
    InstanceConfig inst;
    QString error;
    if (!findInstance(settings, args[0], &inst, &error))
        return fail(error);
    const QUrl typed(args[1].trimmed());
    if (!typed.isValid() || typed.host().isEmpty() ||
        (typed.scheme() != "http" && typed.scheme() != "https"))
        return fail(QStringLiteral("expected an http:// or https:// URL, got \"%1\"").arg(args[1]));

    const QString oldUrl = inst.url;
    const QString newUrl = ResilioClient::guiUrl(typed.toString()).toString();
    if (ResilioClient::guiUrl(oldUrl).toString() == newUrl)
    {
        out << "Instance \"" << inst.name << "\" is already at " << newUrl << "." << Qt::endl;
        return 0;
    }

    QList<InstanceConfig> list = settings.instances();
    for (InstanceConfig &cfg : list)
        if (cfg.id == inst.id)
            cfg.url = newUrl;
    settings.setInstances(list);

    const Credential login = savedLogin(oldUrl);
    QString loginNote;
    if (login.valid && sameHost(oldUrl, newUrl))
    {
        CredentialStore::save(newUrl, login.username, login.password);
        CredentialStore::clear(oldUrl);
        if (ResilioClient::guiUrl(oldUrl).toString() != oldUrl)
            CredentialStore::clear(ResilioClient::guiUrl(oldUrl).toString());
        loginNote = QStringLiteral("its saved login moved with it");
    }
    else if (login.valid)
    {
        loginNote = QStringLiteral("its saved login stays with the old URL, because a password is "
                                   "never sent to another host; log in again in SyncLens");
    }
    else
    {
        loginNote = QStringLiteral("it has no saved login");
    }
    out << "Instance \"" << inst.name << "\" now at " << newUrl << " (was " << oldUrl << "); "
        << loginNote << "." << Qt::endl;
    out << "Restart SyncLens if it is running, so it opens the new URL." << Qt::endl;

    Target target{newUrl, QString(), QString(), inst.id, inst.name, QString()};
    if (login.valid && sameHost(oldUrl, newUrl))
    {
        target.username = login.username;
        target.password = login.password;
        target.loginSource = QStringLiteral("saved");
    }
    ResilioClient client(newUrl, target.username, target.password);
    const QJsonDocument doc = client.call(QStringLiteral("version"), {}, &error);
    if (doc.isNull())
    {
        fail(QStringLiteral("saved, but the check failed: %1").arg(error));
        explainFailure(client, target);
        return 1;
    }
    out << "Checked: Resilio Sync " << doc.object().value("value").toString() << " answers there."
        << Qt::endl;
    return 0;
}

int cmdInstances(const QStringList &args)
{
    if (args.isEmpty())
        return cmdListInstances();
    if (args.first() == "set-url")
        return cmdSetUrl(args.mid(1));
    return fail(QStringLiteral("unknown instances command \"%1\" (see --help)").arg(args.first()));
}

// ---- commands --------------------------------------------------------------

int cmdFolders(ResilioClient &client, bool json)
{
    QJsonArray folders;
    QString error;
    if (!fetchFolders(client, &folders, &error))
        return fail(error);
    if (json)
    {
        printJson(QJsonDocument(folders));
        return 0;
    }
    QList<QStringList> rows = {{"NAME", "STATE", "PEERS", "SIZE", "FILES", "PATH", "ID"}};
    for (const QJsonValue &v : std::as_const(folders))
    {
        const QJsonObject f = v.toObject();
        const bool on = isConnected(f);
        rows.append({
            f.value("name").toString(),
            folderState(f),
            on ? QStringLiteral("%1/%2").arg(f.value("onlinepeerscount").toInt())
                     .arg(f.value("peers").toArray().size())
               : QStringLiteral("-"),
            on ? humanSize(f.value("local_size").toDouble()) : QStringLiteral("-"),
            on ? QString::number(f.value("local_files").toInteger()) : QStringLiteral("-"),
            on ? f.value("path").toString() : QStringLiteral("-"),
            f.value("folderid").toString(),
        });
    }
    printTable(rows);
    return 0;
}

int cmdPeers(ResilioClient &client, const QStringList &args, bool json)
{
    if (args.size() != 1)
        return fail(QStringLiteral("peers needs one folder (name, path or id)"));
    QJsonArray folders;
    QJsonObject folder;
    QString error;
    if (!fetchFolders(client, &folders, &error) || !findFolder(folders, args.first(), &folder, &error))
        return fail(error);
    const QJsonArray peers = folder.value("peers").toArray();
    if (json)
    {
        printJson(QJsonDocument(peers));
        return 0;
    }
    QList<QStringList> rows = {{"NAME", "ONLINE", "LAST SEEN", "LAST SYNC", "FILES", "PEER ID"}};
    for (const QJsonValue &v : peers)
    {
        const QJsonObject p = v.toObject();
        const bool online = p.value("isonline").toBool();
        rows.append({
            p.value("name").toString(),
            online ? QStringLiteral("yes") : QStringLiteral("no"),
            online ? QStringLiteral("now") : when(peerLastSeen(p)),
            when(p.value("lastsynctime").toInteger()),
            QString::number(p.value("has_files").toInteger()),
            p.value("id").toString(),
        });
    }
    printTable(rows);
    return 0;
}

// Folders no peer has been seen on for --days, folders in error, peers not
// seen for --days, and with --root, directories there that are not synced.
int cmdStale(ResilioClient &client, int days, const QString &root)
{
    QJsonArray folders;
    QString error;
    if (!fetchFolders(client, &folders, &error))
        return fail(error);
    const qint64 cutoff = QDateTime::currentSecsSinceEpoch() - qint64(days) * 86400;

    QList<QStringList> rows = {{"KIND", "FOLDER", "DETAIL"}};
    QStringList paths;
    for (const QJsonValue &v : std::as_const(folders))
    {
        const QJsonObject f = v.toObject();
        if (!isConnected(f))
            continue;
        const QString name = f.value("name").toString();
        paths.append(QDir::cleanPath(f.value("path").toString()));
        if (f.value("error").toInt() != 0)
        {
            const QJsonArray errors = f.value("errors").toArray();
            const QString text = errors.isEmpty() ? QString()
                                 : errors.first().toObject().value("data").toObject()
                                       .value("description").toString();
            rows.append({"folder-error", name,
                         QStringLiteral("error %1: %2 (%3 reported)")
                             .arg(f.value("error").toInt())
                             .arg(text.isEmpty() ? QStringLiteral("no description") : text)
                             .arg(errors.size())});
        }

        qint64 newest = 0;
        const QJsonArray peers = f.value("peers").toArray();
        for (const QJsonValue &pv : peers)
        {
            const QJsonObject p = pv.toObject();
            const qint64 seen = peerLastSeen(p);
            newest = qMax(newest, seen);
            if (seen < cutoff)
                rows.append({"peer", name,
                             QStringLiteral("%1 (%2) last seen %3")
                                 .arg(p.value("name").toString(), p.value("id").toString(), when(seen))});
        }
        if (newest < cutoff)
            rows.append({"folder", name,
                         peers.isEmpty() ? QStringLiteral("no peers")
                                         : QStringLiteral("no peer seen since %1").arg(when(newest))});
    }

    if (!root.isEmpty())
    {
        QUrlQuery params;
        params.addQueryItem(QStringLiteral("dir"), root);
        const QJsonDocument doc = client.call(QStringLiteral("getdir"), params, &error);
        if (doc.isNull())
            return fail(error);
        const QJsonArray dirs = doc.object().value("folders").toArray();
        for (const QJsonValue &d : dirs)
        {
            // A directory holding synced folders is not itself unsynced.
            const QString dir = QDir::cleanPath(d.toString());
            const QString base = dir.section('/', -1);
            const bool synced = std::any_of(paths.cbegin(), paths.cend(), [&](const QString &path) {
                return path == dir || path.startsWith(dir + '/');
            });
            if (!synced && !base.startsWith('.'))
                rows.append({"unsynced-dir", base, dir});
        }
    }

    if (rows.size() == 1)
    {
        out << "Nothing stale (peers not seen for " << days << " days)." << Qt::endl;
        return 0;
    }
    printTable(rows);
    return 0;
}

// Disconnects a folder here; --delete-files also deletes its files here,
// --all-devices removes it from every device of this identity.
int cmdRemove(ResilioClient &client, const QStringList &args, bool deleteFiles,
              bool allDevices, bool yes)
{
    if (args.size() != 1)
        return fail(QStringLiteral("remove needs one folder (name, path or id)"));
    QJsonArray folders;
    QJsonObject folder;
    QString error;
    if (!fetchFolders(client, &folders, &error) || !findFolder(folders, args.first(), &folder, &error))
        return fail(error);

    const QString name = folder.value("name").toString();
    const QString path = folder.value("path").toString();
    if (!yes)
    {
        err << "Remove \"" << name << "\" (" << (path.isEmpty() ? QStringLiteral("not connected") : path) << ")"
            << (allDevices ? " from all devices" : " from this device")
            << (deleteFiles ? ", deleting its files here" : ", keeping its files") << "? [y/N] ";
        err.flush();
        QTextStream in(stdin);
        const QString answer = in.readLine().trimmed().toLower();
        if (answer != "y" && answer != "yes")
            return fail(QStringLiteral("not removed"));
    }

    QUrlQuery params;
    params.addQueryItem(QStringLiteral("folderid"), folder.value("folderid").toString());
    params.addQueryItem(QStringLiteral("deletedirectory"), deleteFiles ? "true" : "false");
    params.addQueryItem(QStringLiteral("fromalldevices"), allDevices ? "true" : "false");
    const QJsonDocument doc = client.call(QStringLiteral("removefolder"), params, &error);
    if (doc.isNull())
        return fail(error);
    const QJsonObject reply = doc.object();
    if (reply.value("error").toInt() != 0)
        return fail(QStringLiteral("Resilio refused: %1")
                        .arg(QString::fromUtf8(doc.toJson(QJsonDocument::Compact))));
    out << "Removed \"" << name << "\"." << Qt::endl;
    return 0;
}

} // namespace

int main(int argc, char *argv[])
{
    QCoreApplication app(argc, argv);
    QCoreApplication::setApplicationName(QStringLiteral("synclensctl"));
    QCoreApplication::setApplicationVersion(QStringLiteral(SYNCLENS_VERSION));

    QCommandLineParser p;
    p.setApplicationDescription(QStringLiteral(
        "Query and manage a Resilio Sync instance through its WebUI API.\n"
        "\n"
        "Commands:\n"
        "  instances                  list the instances saved in SyncLens, with their\n"
        "                             URL and whether a login is saved for it\n"
        "  instances set-url INSTANCE URL\n"
        "                             move an instance to a new WebUI URL, with its\n"
        "                             saved login if the host is the same, and check it\n"
        "  folders                    list sync folders with state, peers and size\n"
        "  peers FOLDER               list a folder's peers and when each was last seen\n"
        "  stale [--days N] [--root DIR]\n"
        "                             folders and peers not seen for N days (30), and\n"
        "                             directories under DIR that are not synced\n"
        "  remove FOLDER              disconnect a folder here (asks first; see options)\n"
        "  raw ACTION [KEY=VALUE...]  run any WebUI API action, print its JSON\n"
        "\n"
        "FOLDER is a name, path or id as `folders` shows it.\n"
        "\n"
        "Credentials: SyncLens's saved login for the instance, or --user with\n"
        "SYNCLENS_PASSWORD or --password-file. --url with --instance reaches the\n"
        "instance at another URL with its saved login, if the host is the same."));
    p.addHelpOption();
    p.addVersionOption();
    p.addOptions({
        {{"i", "instance"}, "SyncLens instance, by name or id (default: SyncLens's default).", "name"},
        {{"u", "url"}, "WebUI URL, instead of a saved instance's (with --instance, keeps its login on the same host).", "url"},
        {"user", "WebUI username.", "name"},
        {"password-file", "Read the WebUI password from this file.", "path"},
        {"json", "folders, peers: print JSON instead of a table."},
        {"days", "stale: days without a peer before it counts (default 30).", "n", "30"},
        {"root", "stale: also list directories under this server path that are not synced.", "dir"},
        {"delete-files", "remove: also delete the folder's files on this device."},
        {"all-devices", "remove: remove the folder from every device of this identity."},
        {{"y", "yes"}, "remove: do not ask for confirmation."},
    });
    p.addPositionalArgument("command", "Command to run (see above).");
    p.process(app);

    const QStringList args = p.positionalArguments();
    if (args.isEmpty())
        p.showHelp(1);
    const QString command = args.first();
    const QStringList rest = args.mid(1);

    if (command == "instances")
        return cmdInstances(rest);

    Target target;
    QString error;
    if (!resolveTarget(p, &target, &error))
        return fail(error);
    ResilioClient client(target.url, target.username, target.password);

    int rc = 0;
    if (command == "folders")
    {
        rc = cmdFolders(client, p.isSet("json"));
    }
    else if (command == "peers")
    {
        rc = cmdPeers(client, rest, p.isSet("json"));
    }
    else if (command == "stale")
    {
        bool ok = false;
        const int days = p.value("days").toInt(&ok);
        if (!ok || days < 0)
            return fail(QStringLiteral("--days needs a number"));
        rc = cmdStale(client, days, p.value("root"));
    }
    else if (command == "remove")
    {
        rc = cmdRemove(client, rest, p.isSet("delete-files"), p.isSet("all-devices"), p.isSet("yes"));
    }
    else if (command == "raw")
    {
        rc = cmdRaw(client, rest);
    }
    else
    {
        return fail(QStringLiteral("unknown command \"%1\" (see --help)").arg(command));
    }
    if (rc != 0)
        explainFailure(client, target);
    return rc;
}
