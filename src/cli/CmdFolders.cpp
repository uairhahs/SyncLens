// Folder commands: list, inspect, change and share sync folders.

#include "Cli.h"

#include <QDateTime>
#include <QDir>
#include <QFileInfo>

#include <algorithm>

namespace cli
{

bool fetchFolders(Ctx &c, QJsonArray *folders)
{
    QJsonValue value;
    if (!call(c, QStringLiteral("getsyncfolders"), {{"discovery", "1"}}, &value))
        return false;
    *folders = value.toObject().value("folders").toArray();
    return true;
}

QString folderId(const QJsonObject &folder)
{
    const QJsonValue id = folder.value("folderid");
    return id.isString() ? id.toString() : QString::number(id.toInteger());
}

bool findFolder(Ctx &c, const QString &key, QJsonObject *folder)
{
    QJsonArray folders;
    if (!fetchFolders(c, &folders))
        return false;
    const QString cleanKey = QDir::cleanPath(key);
    QList<QJsonObject> matches;
    for (const QJsonValue &v : std::as_const(folders))
    {
        const QJsonObject f = v.toObject();
        if (folderId(f) == key || (f.contains("path") && QDir::cleanPath(f.value("path").toString()) == cleanKey))
        {
            *folder = f;
            return true;
        }
        if (f.value("name").toString().compare(key, Qt::CaseInsensitive) == 0)
            matches.append(f);
    }
    if (matches.size() == 1)
    {
        *folder = matches.first();
        return true;
    }
    fail(matches.isEmpty() ? QStringLiteral("no folder \"%1\" (see `folders`)").arg(key)
                           : QStringLiteral("%1 folders are named \"%2\"; use the id from `folders`")
                                 .arg(matches.size())
                                 .arg(key));
    return false;
}

namespace
{

// A folder without a path is shared with this identity but not connected here.
bool isConnected(const QJsonObject &f)
{
    return f.contains(QStringLiteral("path"));
}

qint64 peerLastSeen(const QJsonObject &peer)
{
    if (peer.value("isonline").toBool())
        return QDateTime::currentSecsSinceEpoch();
    return qMax(peer.value("lastseentime").toInteger(), peer.value("lastreceivedtime").toInteger());
}

QString folderState(const QJsonObject &f)
{
    if (!isConnected(f))
        return QStringLiteral("available");
    if (f.value("error").toInt() != 0)
        return QStringLiteral("error");
    if (f.value("stopped").toBool())
        return QStringLiteral("stopped");
    if (f.value("paused").toBool())
        return QStringLiteral("paused");
    if (f.value("indexing").toBool())
        return QStringLiteral("indexing");
    const int down = f.value("down_status").toInt(100);
    return down < 100 ? QStringLiteral("syncing %1%").arg(down) : QStringLiteral("synced");
}

// Needs exactly n positional arguments (or between n and max).
bool needArgs(const Ctx &c, qsizetype n, qsizetype max, const QString &usage)
{
    if (c.args.size() >= n && c.args.size() <= max)
        return true;
    fail(QStringLiteral("usage: synclensctl %1").arg(usage));
    return false;
}

// The folder named by the first argument.
bool argFolder(Ctx &c, QJsonObject *folder)
{
    return findFolder(c, c.args.first(), folder);
}

bool requireConnected(const QJsonObject &f)
{
    if (isConnected(f))
        return true;
    fail(QStringLiteral("\"%1\" is not connected on this device (see `connect`)").arg(f.value("name").toString()));
    return false;
}

QString boolText(bool b)
{
    return b ? QStringLiteral("true") : QStringLiteral("false");
}

// ---- folders, folder, peers, stale ---------------------------------------------

int cmdFolders(Ctx &c)
{
    QJsonArray folders;
    if (!fetchFolders(c, &folders))
        return 1;
    if (c.json)
    {
        show(c, folders);
        return 0;
    }
    QList<QStringList> rows = {{"NAME", "STATE", "PEERS", "SIZE", "FILES", "ARCHIVE", "PATH", "ID"}};
    for (const QJsonValue &v : std::as_const(folders))
    {
        const QJsonObject f = v.toObject();
        const bool on = isConnected(f);
        QString archive = QStringLiteral("-");
        if (on)
        {
            QJsonValue prefs;
            const bool keeps = !call(c, "folderpref", {{"id", folderId(f)}}, &prefs) ||
                               prefs.toObject().value("deletetotrash").toBool(true);
            const double size = f.value("archive_size").toDouble();
            archive = keeps ? humanSize(size)
                            : size > 0 ? QStringLiteral("off, %1").arg(humanSize(size)) : QStringLiteral("off");
        }
        rows.append({
            f.value("name").toString(),
            folderState(f),
            on ? QStringLiteral("%1/%2").arg(f.value("onlinepeerscount").toInt()).arg(f.value("peers").toArray().size())
               : QStringLiteral("-"),
            on ? humanSize(f.value("local_size").toDouble()) : QStringLiteral("-"),
            on ? QString::number(f.value("local_files").toInteger()) : QStringLiteral("-"),
            archive,
            on ? f.value("path").toString() : QStringLiteral("-"),
            folderId(f),
        });
    }
    printTable(rows);
    return 0;
}

// folder FOLDER: everything about one folder.
int cmdFolder(Ctx &c)
{
    if (!needArgs(c, 1, 1, "folder FOLDER"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f))
        return 1;
    QJsonObject all = f;
    if (isConnected(f))
    {
        QJsonValue prefs, hosts;
        if (call(c, "folderpref", {{"id", folderId(f)}}, &prefs))
            all.insert("prefs", prefs);
        if (call(c, "knownhosts", {{"id", folderId(f)}, {"isfolder", "true"}}, &hosts))
            all.insert("knownhosts", hosts);
    }
    if (c.json)
    {
        show(c, all);
        return 0;
    }
    const QJsonObject prefs = all.value("prefs").toObject();
    QList<QStringList> rows = {
        {"name", f.value("name").toString()},
        {"id", folderId(f)},
        {"state", folderState(f)},
        {"path", f.value("path").toString("-")},
        {"access", f.value("access").toString(f.value("iswritable").toBool() ? "read-write" : "read-only")},
        {"size", QStringLiteral("%1 in %2 files").arg(humanSize(f.value("local_size").toDouble()))
                     .arg(f.value("local_files").toInteger())},
        {"archive", QStringLiteral("%1 in %2 files at %3, %4")
                        .arg(humanSize(f.value("archive_size").toDouble()))
                        .arg(f.value("archive_files").toInteger())
                        .arg(f.value("archive").toString("-"),
                             prefs.value("deletetotrash").toBool(true) ? "on" : "off")},
        {"peers", QStringLiteral("%1 online of %2").arg(f.value("onlinepeerscount").toInt())
                      .arg(f.value("peers").toArray().size())},
        {"added", when(f.value("date_added").toInteger())},
        {"last change", when(f.value("last_modified").toInteger())},
        {"queue", QStringLiteral("%1 files (%2) down, %3 files (%4) up")
                      .arg(f.value("queue_download_files").toInteger())
                      .arg(humanSize(f.value("queue_download_size").toDouble()))
                      .arg(f.value("queue_upload_files").toInteger())
                      .arg(humanSize(f.value("queue_upload_size").toDouble()))},
        {"errors", QString::number(f.value("errors").toArray().size())},
        {"warnings", QString::number(f.value("warnings").toArray().size())},
    };
    for (auto it = prefs.begin(); it != prefs.end(); ++it)
        rows.append({"pref " + it.key(), cell(it.value())});
    if (all.contains("knownhosts"))
        rows.append({"known hosts", cell(all.value("knownhosts"))});
    printTable(rows);
    return 0;
}

int cmdPeers(Ctx &c)
{
    if (!needArgs(c, 1, 1, "peers FOLDER [--remove PEER]"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f))
        return 1;
    if (c.has("remove"))
    {
        const QString peer = c.opt("remove");
        if (!confirm(c, QStringLiteral("Forget peer %1 for \"%2\"?").arg(peer, f.value("name").toString())))
            return fail(QStringLiteral("not removed"));
        if (!call(c, "removepeer", {{"id", folderId(f)}, {"peerid", peer}, {"isfolder", "true"}}))
            return 1;
        out() << "Removed peer " << peer << "." << Qt::endl;
        return 0;
    }
    const QJsonArray peers = f.value("peers").toArray();
    if (c.json)
    {
        show(c, peers);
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
int cmdStale(Ctx &c)
{
    bool ok = false;
    const int days = c.opt("days").toInt(&ok);
    if (!ok || days < 0)
        return fail(QStringLiteral("--days needs a number"));
    QJsonArray folders;
    if (!fetchFolders(c, &folders))
        return 1;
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
            const QString text = errors.isEmpty()
                                     ? QString()
                                     : errors.first().toObject().value("data").toObject().value("description").toString();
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

    const QString root = c.opt("root");
    if (!root.isEmpty())
    {
        QJsonValue dirs;
        if (!call(c, "getdir", {{"dir", root}}, &dirs))
            return 1;
        for (const QJsonValue &d : dirs.toObject().value("folders").toArray())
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
        out() << "Nothing stale (peers not seen for " << days << " days)." << Qt::endl;
        return 0;
    }
    printTable(rows);
    return 0;
}

// ---- change a folder -----------------------------------------------------------

int cmdRemove(Ctx &c)
{
    if (!needArgs(c, 1, 1, "remove FOLDER [--delete-files] [--all-devices] [-y]"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f))
        return 1;
    const bool deleteFiles = c.has("delete-files");
    const bool allDevices = c.has("all-devices");
    const QString name = f.value("name").toString();
    const QString path = f.value("path").toString();
    if (!confirm(c, QStringLiteral("Remove \"%1\" (%2)%3%4?")
                        .arg(name, path.isEmpty() ? QStringLiteral("not connected") : path,
                             allDevices ? " from all devices" : " from this device",
                             deleteFiles ? ", deleting its files here" : ", keeping its files")))
        return fail(QStringLiteral("not removed"));
    if (!call(c, "removefolder",
              {{"folderid", folderId(f)}, {"deletedirectory", boolText(deleteFiles)},
               {"fromalldevices", boolText(allDevices)}}))
        return 1;
    out() << "Removed \"" << name << "\"." << Qt::endl;
    return 0;
}

// Readable names for folder preferences.
QString prefKey(const QString &key)
{
    if (key == "archive")
        return QStringLiteral("deletetotrash");
    if (key == "priority")
        return QStringLiteral("transferpriority");
    if (key == "lan")
        return QStringLiteral("searchlan");
    if (key == "tracker")
        return QStringLiteral("usetracker");
    if (key == "hosts")
        return QStringLiteral("usehosts");
    return key;
}

// Applies KEY=VALUE changes to a folder's preferences and saves them all, as
// the WebUI does. Values take the type of the current one.
bool setPrefs(Ctx &c, const QString &action, const QString &id, const QStringList &changes, QJsonObject *result)
{
    QJsonValue current;
    if (!call(c, action, {{"id", id}}, &current))
        return false;
    QJsonObject prefs = current.toObject();
    for (const QString &kv : changes)
    {
        const qsizetype eq = kv.indexOf('=');
        if (eq < 1)
            return fail(QStringLiteral("expected KEY=VALUE, got \"%1\"").arg(kv)), false;
        const QString key = prefKey(kv.left(eq));
        const QString text = kv.mid(eq + 1);
        if (!prefs.contains(key) && key != "override")
            return fail(QStringLiteral("no preference \"%1\" (it has: %2)").arg(key, prefs.keys().join(", "))), false;
        const QJsonValue old = prefs.value(key);
        if (old.isBool() || key == "override")
        {
            bool ok = false;
            const bool b = parseBool(text, &ok);
            if (!ok)
                return fail(QStringLiteral("%1 needs on or off, got \"%2\"").arg(key, text)), false;
            prefs.insert(key, b);
        }
        else if (old.isDouble())
        {
            bool ok = false;
            const int n = text.toInt(&ok);
            if (!ok)
                return fail(QStringLiteral("%1 needs a number, got \"%2\"").arg(key, text)), false;
            prefs.insert(key, n);
        }
        else
        {
            prefs.insert(key, text);
        }
    }
    Params params = {{"id", id}};
    for (auto it = prefs.begin(); it != prefs.end(); ++it)
        params.push_back({it.key(), cell(it.value())});
    if (!call(c, "set" + action, params))
        return false;
    QJsonValue after;
    if (!call(c, action, {{"id", id}}, &after))
        return false;
    *result = after.toObject();
    return true;
}

// prefs FOLDER [KEY=VALUE...]
int cmdPrefs(Ctx &c)
{
    if (c.args.isEmpty())
        return fail(QStringLiteral("usage: synclensctl prefs FOLDER [KEY=VALUE...]"));
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    if (c.args.size() == 1)
        return callAndPrint(c, "folderpref", {{"id", folderId(f)}});
    QJsonObject after;
    if (!setPrefs(c, "folderpref", folderId(f), c.args.mid(1), &after))
        return 1;
    show(c, after);
    return 0;
}

// pause [FOLDER] / resume [FOLDER]: one folder, or all syncing.
int pauseOrResume(Ctx &c, bool pause)
{
    const QString verb = pause ? QStringLiteral("pause") : QStringLiteral("resume");
    if (!needArgs(c, 0, 1, verb + " [FOLDER]"))
        return 1;
    if (c.args.isEmpty())
    {
        if (!call(c, "setpause", {{"value", boolText(pause)}}))
            return 1;
        QJsonValue state;
        if (!call(c, "pause", {}, &state))
            return 1;
        const bool paused = !state.toObject().value("sources").toArray().isEmpty();
        out() << (paused ? "All syncing is paused." : "Syncing is running.") << Qt::endl;
        return paused == pause ? 0 : 1;
    }
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    QJsonObject after;
    if (!setPrefs(c, "folderpref", folderId(f), {QStringLiteral("paused=") + boolText(pause)}, &after))
        return 1;
    out() << '"' << f.value("name").toString() << "\" is "
          << (after.value("paused").toBool() ? "paused" : "running") << "." << Qt::endl;
    return after.value("paused").toBool() == pause ? 0 : 1;
}

int cmdPause(Ctx &c)
{
    return pauseOrResume(c, true);
}

int cmdResume(Ctx &c)
{
    return pauseOrResume(c, false);
}

int cmdRescan(Ctx &c)
{
    if (!needArgs(c, 1, 1, "rescan FOLDER"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f) || !call(c, "rescanfolder", {{"id", folderId(f)}}))
        return 1;
    out() << "Rescanning \"" << f.value("name").toString() << "\"." << Qt::endl;
    return 0;
}

// Reads a key or link from an option; "-" reads it from stdin, so it stays
// out of the shell history.
QString secretOption(const Ctx &c, const QString &option)
{
    QString value = c.opt(option);
    if (value == "-")
    {
        QTextStream in(stdin);
        value = in.readLine().trimmed();
    }
    return value;
}

// add PATH [--key KEY | --link LINK] [--selective] [--force]
int cmdAdd(Ctx &c)
{
    if (!needArgs(c, 1, 1, "add PATH [--key KEY | --link LINK] [--selective] [--force]"))
        return 1;
    const QString path = QFileInfo(c.args.first()).isRelative() && !c.has("url")
                             ? QFileInfo(c.args.first()).absoluteFilePath()
                             : c.args.first();
    const QString selective = boolText(c.has("selective"));
    Params params;
    QString action;
    if (c.has("link"))
    {
        action = QStringLiteral("addlink");
        params = {{"link", secretOption(c, "link")}, {"path", path}, {"selectivesync", selective}};
    }
    else
    {
        action = QStringLiteral("addsyncfolder");
        params = {{"path", path}, {"selectivesync", selective}};
        if (c.has("key"))
            params.push_back({"secret", secretOption(c, "key")});
        else if (!confirm(c, QStringLiteral("Create a new folder at %1? It joins this identity on every linked device.").arg(path)))
            return fail(QStringLiteral("not added"));
    }
    if (c.has("force"))
        params.push_back({"force", "true"});
    QJsonValue value;
    if (!call(c, action, params, &value))
        return 1;
    out() << "Added " << path << "." << Qt::endl;
    return 0;
}

// connect FOLDER [PATH] [--selective] [--force]: an available folder, here.
int cmdConnect(Ctx &c)
{
    if (!needArgs(c, 1, 2, "connect FOLDER [PATH] [--selective] [--force]"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f))
        return 1;
    if (isConnected(f))
        return fail(QStringLiteral("\"%1\" is already connected at %2").arg(f.value("name").toString(), f.value("path").toString()));
    QString path = c.args.value(1);
    if (path.isEmpty())
    {
        QJsonValue suggested;
        if (!call(c, "getsuggestedpath", {{"foldername", f.value("name").toString()}}, &suggested))
            return 1;
        path = suggested.toObject().value("path").toString();
    }
    Params params = {{"folderid", folderId(f)}, {"path", path}, {"selectivesync", boolText(c.has("selective"))}};
    if (c.has("force"))
        params.push_back({"force", "true"});
    if (!call(c, "adddisconnectedfolder", params))
        return 1;
    out() << "Connected \"" << f.value("name").toString() << "\" at " << path << "." << Qt::endl;
    return 0;
}

int cmdMove(Ctx &c)
{
    if (!needArgs(c, 2, 2, "move FOLDER NEWPATH [--force]"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    Params params = {{"folderid", folderId(f)}, {"newpath", c.args[1]}};
    if (c.has("force"))
        params.push_back({"force", "true"});
    if (!call(c, "updatepath", params))
        return 1;
    out() << '"' << f.value("name").toString() << "\" now at " << c.args[1] << "." << Qt::endl;
    return 0;
}

int cmdSelective(Ctx &c)
{
    if (!needArgs(c, 2, 2, "selective FOLDER on|off [--clear]"))
        return 1;
    bool ok = false;
    const bool on = parseBool(c.args[1], &ok);
    if (!ok)
        return fail(QStringLiteral("selective needs on or off"));
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    Params params = {{"folderid", folderId(f)}, {"selectivesync", boolText(on)}};
    if (on && c.has("clear"))
        params.push_back({"clearfoldercontents", "true"});
    if (!call(c, "setselectivesync", params))
        return 1;
    out() << "Selective sync " << (on ? "on" : "off") << " for \"" << f.value("name").toString() << "\"." << Qt::endl;
    return 0;
}

// files FOLDER [PATH] [--select | --unselect [--all-devices]]
int cmdFiles(Ctx &c)
{
    if (!needArgs(c, 1, 2, "files FOLDER [PATH] [--select | --unselect [--all-devices]] [-y]"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    const QString path = c.args.value(1);
    if (c.has("select") || c.has("unselect"))
    {
        if (path.isEmpty())
            return fail(QStringLiteral("--select and --unselect need a PATH inside the folder"));
        const bool everywhere = c.has("all-devices");
        if (everywhere && c.has("select"))
            return fail(QStringLiteral("--all-devices goes with --unselect: it deletes the path on every device"));
        if (everywhere &&
            !confirm(c, QStringLiteral("Delete \"%1\" in \"%2\" from every device, this one included?")
                            .arg(path, f.value("name").toString())))
            return fail(QStringLiteral("not deleted"));
        Params params = {{"folderid", folderId(f)}, {"path", path}, {"selected", boolText(c.has("select"))}};
        if (everywhere)
            params.push_back({"removefromall", "true"});
        if (!call(c, "setfilemode", params))
            return 1;
        out() << path
              << (c.has("select") ? " will be downloaded."
                  : everywhere    ? " is being deleted from every device."
                                  : " is now a placeholder.")
              << Qt::endl;
        return 0;
    }
    QJsonValue value;
    if (!call(c, "getfileslist", {{"folderid", folderId(f)}, {"path", path}}, &value))
        return 1;
    const QJsonArray files = value.toObject().value("files").toArray();
    if (c.json)
    {
        show(c, files);
        return 0;
    }
    QList<QStringList> rows = {{"NAME", "TYPE", "SIZE", "SELECTED", "PROGRESS"}};
    for (const QJsonValue &v : files)
    {
        const QJsonObject o = v.toObject();
        const bool dir = o.value("type").toInt() == 2;
        rows.append({o.value("name").toString() + (dir ? "/" : ""), dir ? "dir" : "file",
                     dir ? "-" : humanSize(o.value("size").toDouble()),
                     o.value("selectedfordownload").toBool() ? "yes" : "no",
                     o.contains("progress") ? QString::number(int(o.value("progress").toString().toDouble() * 100)) + "%"
                                            : QStringLiteral("-")});
    }
    printTable(rows);
    return 0;
}

int permissionCode(const QString &name)
{
    if (name == "ro" || name == "read-only")
        return 2;
    if (name == "rw" || name == "read-write")
        return 3;
    if (name == "owner")
        return 4;
    return 0;
}

// link FOLDER [--permissions ro|rw|owner] [--expires DAYS] [--uses N] [--approve]
// link --check LINK
int cmdLink(Ctx &c)
{
    if (c.has("check"))
        return callAndPrint(c, "parselink", {{"link", secretOption(c, "check")}});
    if (!needArgs(c, 1, 1, "link FOLDER [--permissions ro|rw|owner] [--expires DAYS] [--uses N] [--approve]"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    const int permissions = permissionCode(c.has("permissions") ? c.opt("permissions") : QStringLiteral("ro"));
    if (!permissions)
        return fail(QStringLiteral("--permissions is ro, rw or owner"));
    bool ok = true;
    const qint64 days = c.has("expires") ? c.opt("expires").toLongLong(&ok) : 0;
    if (!ok || days < 0)
        return fail(QStringLiteral("--expires needs a number of days"));
    const qint64 uses = c.has("uses") ? c.opt("uses").toLongLong(&ok) : 0;
    if (!ok || uses < 0)
        return fail(QStringLiteral("--uses needs a number"));
    QJsonValue value;
    if (!call(c, "getsynclink",
              {{"folderid", folderId(f)}, {"permissions", QString::number(permissions)},
               {"timelimit", QString::number(days * 86400)}, {"clicklimit", QString::number(uses)},
               {"askapproval", boolText(c.has("approve"))}},
              &value))
        return 1;
    // The link is what was asked for, so it is not hidden.
    out() << (value.isString() ? value.toString() : cell(value)) << Qt::endl;
    return 0;
}

// key new | key check KEY: generate or describe a folder key.
int cmdKey(Ctx &c)
{
    if (c.args.value(0) == "new" && c.args.size() == 1)
    {
        QJsonValue value;
        if (!call(c, "secret", {}, &value))
            return 1;
        const QJsonObject o = value.toObject();
        if (c.json)
            printJson(o);
        else
            printTable({{"read-write", o.value("secret").toString()}, {"read-only", o.value("readonlysecret").toString()}});
        return 0;
    }
    if (c.args.value(0) == "check" && c.args.size() == 2)
    {
        QString key = c.args[1];
        if (key == "-")
        {
            QTextStream in(stdin);
            key = in.readLine().trimmed();
        }
        QJsonValue value;
        if (!call(c, "secret", {{"secret", key}}, &value))
            return 1;
        static const QStringList types = {"invalid", "read-write", "read-only", "invite", "encrypted"};
        const int type = value.toObject().value("secrettype").toInt();
        out() << "A " << types.value(type, QString::number(type)) << " key"
              << (value.toObject().value("canencrypt").toBool() ? " that can make an encrypted copy" : "") << "."
              << Qt::endl;
        return 0;
    }
    return fail(QStringLiteral("usage: synclensctl key new | key check KEY (- reads it from stdin)"));
}

// hosts FOLDER [HOST:PORT...] [--clear]
int cmdHosts(Ctx &c)
{
    if (c.args.isEmpty())
        return fail(QStringLiteral("usage: synclensctl hosts FOLDER [HOST:PORT...] [--clear]"));
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    if (c.args.size() > 1 || c.has("clear"))
    {
        const QStringList hosts = c.args.mid(1);
        if (!call(c, "setknownhosts", {{"id", folderId(f)}, {"hosts", hosts.join(',')}, {"isfolder", "true"}}))
            return 1;
    }
    return callAndPrint(c, "knownhosts", {{"id", folderId(f)}, {"isfolder", "true"}});
}

int cmdQueue(Ctx &c)
{
    if (!needArgs(c, 2, 2, "queue FOLDER PEER"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    // A peer by name or id.
    QString peer = c.args[1];
    for (const QJsonValue &v : f.value("peers").toArray())
        if (v.toObject().value("name").toString().compare(peer, Qt::CaseInsensitive) == 0)
            peer = v.toObject().value("id").toString();
    QJsonValue value;
    if (!call(c, "queue", {{"id", folderId(f)}, {"peer", peer}}, &value))
        return 1;
    const QJsonArray files = value.toObject().value("files").toArray();
    if (c.json)
    {
        show(c, files);
        return 0;
    }
    QList<QStringList> rows = {{"DIRECTION", "SIZE", "FILE"}};
    for (const QJsonValue &v : files)
    {
        const QJsonObject o = v.toObject();
        rows.append({o.value("action").toString(), humanSize(o.value("size").toDouble()), o.value("file").toString()});
    }
    printTable(rows);
    out() << value.toObject().value("totalfiles").toInteger() << " files queued." << Qt::endl;
    return 0;
}

// warnings FOLDER [ID] [--ignore | --fix PATH | --recheck]
int cmdWarnings(Ctx &c)
{
    if (!needArgs(c, 1, 2, "warnings FOLDER [ID] [--ignore [--path P] | --fix PATH | --recheck]"))
        return 1;
    QJsonObject f;
    if (!argFolder(c, &f) || !requireConnected(f))
        return 1;
    const QString id = folderId(f);
    if (c.has("recheck"))
    {
        if (!call(c, "rechecklockedfiles", {{"id", id}}))
            return 1;
        out() << "Rechecking locked files." << Qt::endl;
        return 0;
    }
    if (c.has("fix"))
    {
        if (!call(c, "fixinvalidatedfiles", {{"id", id}, {"path", c.opt("fix")}, {"isfolder", "true"}}))
            return 1;
        out() << "Re-syncing " << c.opt("fix") << "." << Qt::endl;
        return 0;
    }
    if (c.args.size() == 1)
    {
        const QJsonArray warnings = f.value("warnings").toArray();
        if (c.json || warnings.isEmpty() || !warnings.first().isObject())
        {
            show(c, warnings);
            return 0;
        }
        show(c, warnings);
        return 0;
    }
    const QString warning = c.args[1];
    if (c.has("ignore"))
    {
        const bool ok = c.has("path")
                            ? call(c, "ignoreinvalidatedfiles",
                                   {{"id", id}, {"warning_id", warning}, {"path", c.opt("path")}, {"isfolder", "true"}})
                            : call(c, "ignorewarning", {{"id", id}, {"warning_id", warning}, {"isfolder", "true"}});
        if (!ok)
            return 1;
        out() << "Ignored warning " << warning << "." << Qt::endl;
        return 0;
    }
    QJsonValue info;
    if (!call(c, "getwarninginfo", {{"id", id}, {"warning_id", warning}, {"isfolder", "true"}}, &info))
        return 1;
    show(c, info);
    // "No source": also list the files no online peer has.
    QJsonValue tree;
    if (info.toObject().value("type").toInt() == 7 &&
        call(c, "buildnosourcewarningtree", {{"id", id}, {"warning_id", warning}, {"isfolder", "true"}}, &tree))
        show(c, tree);
    return 0;
}

// ---- the Resilio host's file system --------------------------------------------

int cmdBrowse(Ctx &c)
{
    if (!needArgs(c, 1, 1, "browse PATH"))
        return 1;
    QJsonValue attr, dirs;
    if (!call(c, "getattr", {{"path", c.args.first()}}, &attr))
        return 1;
    const QJsonObject a = attr.toObject();
    if (c.json)
    {
        QJsonObject all = a;
        if (a.value("dir").toBool() && call(c, "getdir", {{"dir", c.args.first()}}, &dirs))
            all.insert("dirs", dirs.toObject().value("folders"));
        printJson(all);
        return 0;
    }
    out() << c.args.first() << ": " << (a.value("dir").toBool() ? "directory" : "file") << ", "
          << (a.value("write").toBool() ? "writable" : "read-only") << ", "
          << humanSize(a.value("available_space").toDouble()) << " free" << Qt::endl;
    if (a.value("dir").toBool() && call(c, "getdir", {{"dir", c.args.first()}}, &dirs))
        for (const QJsonValue &d : dirs.toObject().value("folders").toArray())
            out() << "  " << d.toString() << '\n';
    out().flush();
    return 0;
}

int cmdMkdir(Ctx &c)
{
    if (!needArgs(c, 1, 1, "mkdir PATH") || !call(c, "adddir", {{"dir", c.args.first()}}))
        return 1;
    out() << "Created " << c.args.first() << "." << Qt::endl;
    return 0;
}

// paths [--folders DIR] [--files DIR]: where new folders and received files go.
int cmdPaths(Ctx &c)
{
    if (c.has("folders") && !call(c, "setfoldersstoragepath", {{"path", c.opt("folders")}}))
        return 1;
    if (c.has("files"))
    {
        QJsonValue current;
        if (!call(c, "filejobpath", {}, &current) ||
            !call(c, "setfilejobpath",
                  {{"path", c.opt("files")}, {"show_always", cell(current.toObject().value("show_always"))}}))
            return 1;
    }
    QJsonValue def, storage, files;
    if (!call(c, "getfoldersettings", {}, &def) || !call(c, "getfoldersstoragepath", {}, &storage) ||
        !call(c, "filejobpath", {}, &files))
        return 1;
    const QJsonObject all{{"default", def.toObject().value("folders").toObject().value("default")},
                          {"folders", storage},
                          {"files", files.toObject().value("path")}};
    if (c.json)
    {
        printJson(all);
        return 0;
    }
    printTable({{"new folders", all.value("default").toString()},
                {"folders from links", all.value("folders").toString()},
                {"received files", all.value("files").toString()}});
    return 0;
}

} // namespace

QList<Command> folderCommands()
{
    const QString g = QStringLiteral("Folders");
    return {
        {"folders", g, "", "list folders with state, peers, size and archive", cmdFolders},
        {"folder", g, "FOLDER", "everything about one folder", cmdFolder},
        {"peers", g, "FOLDER [--remove PEER]", "a folder's peers and when each was last seen", cmdPeers},
        {"stale", g, "[--days N] [--root DIR]", "quiet peers and folders, folders in error, unsynced dirs", cmdStale},
        {"prefs", g, "FOLDER [KEY=VALUE...]", "show or change preferences (archive=off, paused=on, ...)", cmdPrefs},
        {"pause", g, "[FOLDER]", "pause one folder, or all syncing", cmdPause},
        {"resume", g, "[FOLDER]", "resume one folder, or all syncing", cmdResume},
        {"rescan", g, "FOLDER", "rescan a folder for changes now", cmdRescan},
        {"add", g, "PATH [--key KEY | --link LINK]", "add a folder: new, or joined by key or link", cmdAdd},
        {"connect", g, "FOLDER [PATH]", "connect a folder this identity has but this device does not", cmdConnect},
        {"move", g, "FOLDER NEWPATH", "point a folder at another directory", cmdMove},
        {"selective", g, "FOLDER on|off [--clear]", "turn selective sync on or off", cmdSelective},
        {"files", g, "FOLDER [PATH] [--select|--unselect]", "list files; select them or make placeholders", cmdFiles},
        {"link", g, "FOLDER [--permissions ro|rw|owner]", "create a share link (link --check LINK describes one)", cmdLink},
        {"key", g, "new | check KEY", "generate or describe a folder key", cmdKey},
        {"hosts", g, "FOLDER [HOST:PORT...] [--clear]", "show or set a folder's known hosts", cmdHosts},
        {"queue", g, "FOLDER PEER", "files queued between this device and a peer", cmdQueue},
        {"warnings", g, "FOLDER [ID] [--ignore|--fix P|--recheck]", "a folder's warnings, and acting on them", cmdWarnings},
        {"remove", g, "FOLDER [--delete-files] [--all-devices]", "disconnect a folder here (asks first)", cmdRemove},
        {"browse", g, "PATH", "a path on the Resilio host: kind, space, subdirectories", cmdBrowse},
        {"mkdir", g, "PATH", "create a directory on the Resilio host", cmdMkdir},
        {"paths", g, "[--folders DIR] [--files DIR]", "where new folders and received files go", cmdPaths},
    };
}

} // namespace cli
