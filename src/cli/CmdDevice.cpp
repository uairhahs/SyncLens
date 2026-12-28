// Device commands: this Resilio Sync's state, settings, statistics, identity
// and licence.

#include "Cli.h"

#include <QDateTime>
#include <QJsonDocument>

#include <cstdio>

#ifdef Q_OS_UNIX
#include <termios.h>
#include <unistd.h>
#endif

namespace cli
{

namespace
{

QString boolText(bool b)
{
    return b ? QStringLiteral("true") : QStringLiteral("false");
}

// Splits KEY=VALUE arguments; fails on anything else.
bool keyValues(const QStringList &args, Params *params)
{
    for (const QString &kv : args)
    {
        const qsizetype eq = kv.indexOf('=');
        if (eq < 1)
            return fail(QStringLiteral("expected KEY=VALUE, got \"%1\"").arg(kv)), false;
        params->push_back({kv.left(eq), kv.mid(eq + 1)});
    }
    return true;
}

// "on"/"off" and the like as "true"/"false"; anything else as it is.
QString normaliseValue(const QString &text)
{
    bool ok = false;
    const bool b = parseBool(text, &ok);
    return ok ? boolText(b) : text;
}

// Reads a line from the terminal without echoing it (or from a pipe).
QString readSecret(const QString &prompt)
{
    err() << prompt;
    err().flush();
#ifdef Q_OS_UNIX
    termios old{};
    const bool tty = isatty(STDIN_FILENO) && tcgetattr(STDIN_FILENO, &old) == 0;
    if (tty)
    {
        termios quiet = old;
        quiet.c_lflag &= ~tcflag_t(ECHO);
        tcsetattr(STDIN_FILENO, TCSANOW, &quiet);
    }
#endif
    QTextStream in(stdin);
    const QString line = in.readLine();
#ifdef Q_OS_UNIX
    if (tty)
    {
        tcsetattr(STDIN_FILENO, TCSANOW, &old);
        err() << '\n';
        err().flush();
    }
#endif
    return line;
}

// ---- state ---------------------------------------------------------------------

int cmdStatus(Ctx &c)
{
    QJsonValue version, statuses, pause, stats;
    if (!call(c, "version", {}, &version) || !call(c, "getstatuses", {}, &statuses) || !call(c, "pause", {}, &pause))
        return 1;
    call(c, "getsessionstats", {}, &stats);
    const QJsonObject s = statuses.toObject();
    const QJsonArray sources = pause.toObject().value("sources").toArray();
    if (c.json)
    {
        printJson(QJsonObject{{"version", version}, {"statuses", s}, {"pause", pause}, {"session", stats}});
        return 0;
    }
    const QJsonObject speed = s.value("speed").toObject();
    const QJsonObject moved = stats.toObject().value("transferred").toObject();
    printTable({
        {"version", version.toString()},
        {"syncing", sources.isEmpty() ? QStringLiteral("running") : QStringLiteral("paused")},
        {"cpu", QString::number(s.value("cpu").toInt()) + "%"},
        {"disk", QString::number(s.value("disk").toInt()) + "%"},
        {"speed", QStringLiteral("%1/s down, %2/s up")
                      .arg(humanSize(speed.value("downspeed").toDouble()), humanSize(speed.value("upspeed").toDouble()))},
        {"this session", QStringLiteral("%1 down, %2 up")
                             .arg(humanSize(moved.value("down").toDouble()), humanSize(moved.value("up").toDouble()))},
        {"errors", QString::number(s.value("errors").toInt())},
        {"warnings", QString::number(s.value("warnings").toInt())},
    });
    return 0;
}

int cmdInfo(Ctx &c)
{
    QJsonValue version, app, system;
    if (!call(c, "version", {}, &version) || !call(c, "getappinfo", {}, &app) || !call(c, "getsysteminfo", {}, &system))
        return 1;
    QJsonObject all = system.toObject();
    all.insert("version", version);
    const QJsonObject a = app.toObject();
    for (auto it = a.begin(); it != a.end(); ++it)
        all.insert(it.key(), it.value());
    if (c.json)
    {
        printJson(all);
        return 0;
    }
    printTable({
        {"version", version.toString()},
        {"host", all.value("hostname").toString()},
        {"os", all.value("os").toString()},
        {"user", all.value("username").toString()},
        {"installed", when(all.value("install").toInteger())},
        {"placeholders", all.value("placeholders_enabled").toBool() ? "on" : "off"},
        {"language", all.value("language").toString()},
    });
    return 0;
}

// ---- settings ------------------------------------------------------------------

// settings [KEY=VALUE...]
int cmdSettings(Ctx &c)
{
    if (!c.args.isEmpty())
    {
        QJsonValue current;
        if (!call(c, "settings", {}, &current))
            return 1;
        Params params;
        if (!keyValues(c.args, &params))
            return 1;
        for (auto &kv : params)
        {
            if (!current.toObject().contains(kv.first))
                return fail(QStringLiteral("no setting \"%1\" (see `settings`)").arg(kv.first));
            kv.second = normaliseValue(kv.second);
        }
        if (!call(c, "setsettings", params))
            return 1;
    }
    return callAndPrint(c, "settings");
}

// advanced [NAME=VALUE...]: one call per setting, as the WebUI does.
int cmdAdvanced(Ctx &c)
{
    QJsonValue list;
    if (!call(c, "advancedsettings", {}, &list))
        return 1;
    if (!c.args.isEmpty())
    {
        Params params;
        if (!keyValues(c.args, &params))
            return 1;
        for (const auto &kv : std::as_const(params))
        {
            QJsonObject setting;
            for (const QJsonValue &v : list.toArray())
                if (v.toObject().value("name").toString() == kv.first)
                    setting = v.toObject();
            if (setting.isEmpty())
                return fail(QStringLiteral("no advanced setting \"%1\" (see `advanced`)").arg(kv.first));
            const QString value = setting.value("type").toString() == "boolean" ? normaliseValue(kv.second) : kv.second;
            if (!call(c, "setadvancedsettings", {{kv.first, value}}))
                return 1;
        }
        if (!call(c, "advancedsettings", {}, &list))
            return 1;
    }
    if (c.json)
    {
        show(c, list);
        return 0;
    }
    QList<QStringList> rows = {{"NAME", "VALUE", "DEFAULT", ""}};
    for (const QJsonValue &v : list.toArray())
    {
        const QJsonObject o = v.toObject();
        const QString value = cell(o.value("value"));
        const QString def = cell(o.value("default_value"));
        rows.append({o.value("name").toString(), value, def, value == def ? QString() : QStringLiteral("changed")});
    }
    printTable(rows);
    return 0;
}

int cmdProxy(Ctx &c)
{
    if (!c.args.isEmpty())
    {
        QJsonValue current;
        if (!call(c, "proxysettings", {}, &current))
            return 1;
        // The WebUI sends the whole set; start from the current one.
        QJsonObject proxy = current.toObject();
        Params changes;
        if (!keyValues(c.args, &changes))
            return 1;
        for (const auto &kv : std::as_const(changes))
            proxy.insert(kv.first, normaliseValue(kv.second));
        Params params;
        for (auto it = proxy.begin(); it != proxy.end(); ++it)
            params.push_back({it.key(), cell(it.value())});
        if (!call(c, "setproxysettings", params))
            return 1;
    }
    return callAndPrint(c, "proxysettings");
}

// scheduler [--enable | --disable] [--rules JSON]
int cmdScheduler(Ctx &c)
{
    QJsonValue value;
    QJsonObject reply;
    if (!call(c, "getscheduler", {}, &value, &reply))
        return 1;
    bool enabled = reply.value("enabled").toBool();
    QJsonArray rules = value.toObject().value("rules").toArray();
    if (c.has("enable") || c.has("disable") || c.has("rules"))
    {
        if (c.has("enable"))
            enabled = true;
        if (c.has("disable"))
            enabled = false;
        if (c.has("rules"))
        {
            QJsonParseError e{};
            const QJsonDocument doc = QJsonDocument::fromJson(c.opt("rules").toUtf8(), &e);
            if (!doc.isArray())
                return fail(QStringLiteral("--rules needs a JSON array, as `scheduler --json` shows"));
            rules = doc.array();
        }
        if (!call(c, "setscheduler",
                  {{"enabled", boolText(enabled)},
                   {"rules", QString::fromUtf8(QJsonDocument(rules).toJson(QJsonDocument::Compact))}}))
            return 1;
        if (!call(c, "getscheduler", {}, &value, &reply))
            return 1;
        enabled = reply.value("enabled").toBool();
        rules = value.toObject().value("rules").toArray();
    }
    if (c.json)
    {
        printJson(QJsonObject{{"enabled", enabled}, {"rules", rules}});
        return 0;
    }
    out() << "Speed-limit schedule: " << (enabled ? "on" : "off") << ", " << rules.size()
          << (rules.size() == 1 ? " rule" : " rules") << "." << Qt::endl;
    if (!rules.isEmpty())
        printValue(rules, false);
    return 0;
}

int cmdDebug(Ctx &c)
{
    if (c.args.size() > 1)
        return fail(QStringLiteral("usage: synclensctl debug [on|off]"));
    if (c.args.size() == 1)
    {
        bool ok = false;
        const bool on = parseBool(c.args.first(), &ok);
        if (!ok)
            return fail(QStringLiteral("debug takes on or off"));
        if (!call(c, "setdebugmode", {{"value", boolText(on)}}))
            return 1;
    }
    QJsonValue value;
    if (!call(c, "debugmode", {}, &value))
        return 1;
    out() << "Debug logging is " << (value.toBool() ? "on" : "off") << "." << Qt::endl;
    return 0;
}

// ---- statistics and logs -------------------------------------------------------

int cmdStats(Ctx &c)
{
    if (c.has("reset"))
    {
        if (!call(c, "resetsessionstats"))
            return 1;
        out() << "Session counters reset." << Qt::endl;
    }
    QJsonValue stats, peers;
    if (!call(c, "getsessionstats", {}, &stats) || !call(c, "getpeersstat", {}, &peers))
        return 1;
    if (c.json)
    {
        show(c, QJsonObject{{"session", stats}, {"peers", peers}});
        return 0;
    }
    const QJsonObject s = stats.toObject();
    auto pair = [&](const char *key, bool rate) {
        const QJsonObject o = s.value(key).toObject();
        const QString suffix = rate ? "/s" : "";
        return QStringLiteral("%1%3 down, %2%3 up")
            .arg(humanSize(o.value("down").toDouble()), humanSize(o.value("up").toDouble()), suffix);
    };
    printTable({{"this session", pair("transferred", false)},
                {"in total", pair("total_transferred", false)},
                {"top speed", pair("max_speed", true)}});
    QList<QStringList> rows = {{"PEER", "ONLINE", "DIRECT", "DOWN", "UP", "FOLDER"}};
    for (const QJsonValue &v : peers.toArray())
    {
        const QJsonObject p = v.toObject();
        const QJsonObject speed = p.value("speed").toObject();
        rows.append({p.value("name").toString(), p.value("online").toBool() ? "yes" : "no",
                     p.value("direct").toBool() ? "yes" : "relay", humanSize(speed.value("down").toDouble()) + "/s",
                     humanSize(speed.value("up").toDouble()) + "/s", cell(p.value("transfer_id"))});
    }
    if (rows.size() > 1)
    {
        out() << '\n';
        printTable(rows);
    }
    return 0;
}

// chart cpu|down|up | chart disk ID load|queue|read|write|jobs  [--minutes N]
int cmdChart(Ctx &c)
{
    static const QStringList kinds = {"cpu", "down", "up"};
    static const QStringList diskKinds = {"load", "queue", "read", "write", "jobs"};
    bool ok = true;
    const int minutes = c.has("minutes") ? c.opt("minutes").toInt(&ok) : 10;
    if (!ok || minutes <= 0)
        return fail(QStringLiteral("--minutes needs a number"));
    const QString from = QString::number(QDateTime::currentSecsSinceEpoch() - qint64(minutes) * 60);
    QString action;
    Params params;
    if (c.args.size() == 1 && kinds.contains(c.args.first()))
    {
        action = QStringLiteral("getchartdata");
        params = {{"type", QString::number(kinds.indexOf(c.args.first()))}, {"from", from}, {"to", "0"}};
    }
    else if (c.args.size() == 3 && c.args.first() == "disk" && diskKinds.contains(c.args[2]))
    {
        action = QStringLiteral("getdiskchartdata");
        params = {{"type", QString::number(diskKinds.indexOf(c.args[2]))}, {"id", c.args[1]}, {"from", from}, {"to", "0"}};
    }
    else
    {
        return fail(QStringLiteral("usage: synclensctl chart cpu|down|up, or chart disk ID load|queue|read|write|jobs"));
    }
    QJsonValue value;
    if (!call(c, action, params, &value))
        return 1;
    if (c.json)
    {
        printJson(value);
        return 0;
    }
    // Resilio sends the newest first; print the oldest first.
    QJsonArray points;
    for (const QJsonValue &v : value.toArray())
        points.prepend(v);
    const bool bytes = c.args.first() == "down" || c.args.first() == "up" || c.args.value(2) == "read" ||
                       c.args.value(2) == "write";
    QList<QStringList> rows = {{"TIME", "VALUE"}};
    for (const QJsonValue &v : std::as_const(points))
    {
        const QJsonObject o = v.toObject();
        const double n = o.value("value").toDouble();
        rows.append({QDateTime::fromSecsSinceEpoch(o.value("time").toInteger()).toString("HH:mm:ss"),
                     bytes ? humanSize(n) + "/s" : QString::number(n)});
    }
    printTable(rows);
    return 0;
}

int cmdDisks(Ctx &c)
{
    return callAndPrint(c, "getdisksinfo");
}

int cmdErrors(Ctx &c)
{
    QJsonValue core, perf;
    if (!call(c, "getcoreerrors", {}, &core) || !call(c, "getperformancewarnings", {}, &perf))
        return 1;
    if (c.json)
    {
        printJson(QJsonObject{{"errors", core}, {"performance", perf}});
        return 0;
    }
    if (core.toArray().isEmpty() && perf.toArray().isEmpty())
    {
        out() << "No errors or performance warnings." << Qt::endl;
        return 0;
    }
    if (!core.toArray().isEmpty())
        printValue(core, false);
    if (!perf.toArray().isEmpty())
        printValue(perf, false);
    return 0;
}

// history [--limit N] [--folder FOLDER]
int cmdHistory(Ctx &c)
{
    bool ok = true;
    const int limit = c.has("limit") ? c.opt("limit").toInt(&ok) : 20;
    if (!ok || limit <= 0)
        return fail(QStringLiteral("--limit needs a number"));
    QString folder;
    if (c.has("folder"))
    {
        QJsonObject f;
        if (!findFolder(c, c.opt("folder"), &f))
            return 1;
        folder = folderId(f);
    }
    // Filtering by folder happens here, so fetch more to fill the page.
    QJsonValue value;
    if (!call(c, "history", {{"start", "0"}, {"length", QString::number(folder.isEmpty() ? limit : limit * 20)}}, &value))
        return 1;
    QJsonArray events;
    for (const QJsonValue &v : value.toArray())
        if (folder.isEmpty() || cell(v.toObject().value("folder").toObject().value("id")) == folder)
            if (events.size() < limit)
                events.append(v);
    if (c.json)
    {
        printJson(events);
        return 0;
    }
    QList<QStringList> rows = {{"TIME", "FOLDER", "EVENT"}};
    for (const QJsonValue &v : std::as_const(events))
    {
        const QJsonObject o = v.toObject();
        rows.append({QDateTime::fromSecsSinceEpoch(o.value("timestamp").toInteger()).toString("yyyy-MM-dd HH:mm:ss"),
                     o.value("folder").toObject().value("name").toString(), o.value("msg").toString()});
    }
    printTable(rows);
    return 0;
}

// events [--follow]: waits for new events (long poll), once or until stopped.
int cmdEvents(Ctx &c)
{
    do
    {
        QJsonValue value;
        if (!call(c, "events", {}, &value))
            return 1;
        if (c.json)
        {
            const QJsonDocument doc = value.isArray() ? QJsonDocument(value.toArray()) : QJsonDocument(value.toObject());
            out() << doc.toJson(QJsonDocument::Compact) << Qt::endl;
        }
        else
        {
            for (const QJsonValue &v : value.toArray())
                out() << QDateTime::currentDateTime().toString("HH:mm:ss") << "  " << cell(v) << Qt::endl;
        }
    } while (c.has("follow"));
    return 0;
}

int cmdNotifications(Ctx &c)
{
    if (c.has("delete"))
    {
        if (!call(c, "deletenotification", {{"id", c.opt("delete")}}))
            return 1;
        out() << "Dismissed notification " << c.opt("delete") << "." << Qt::endl;
        return 0;
    }
    return callAndPrint(c, "getnotifications");
}

int cmdRequests(Ctx &c)
{
    return callAndPrint(c, "getpendingrequests");
}

// ---- lifecycle -----------------------------------------------------------------

int cmdUpdate(Ctx &c)
{
    if (c.has("install"))
    {
        if (!confirm(c, QStringLiteral("Check for an update and install it now? Resilio Sync restarts.")))
            return fail(QStringLiteral("not updated"));
        return callAndPrint(c, "checkforupdate");
    }
    QJsonValue value;
    QJsonObject reply;
    if (!call(c, "checknewversion", {}, &value, &reply))
        return 1;
    QJsonValue current;
    call(c, "version", {}, &current);
    const QJsonObject v = reply.value("version").toObject();
    if (c.json)
    {
        printJson(QJsonObject{{"current", current}, {"available", v}});
        return 0;
    }
    const QJsonValue newer = v.value("version");
    if (newer.toVariant().toString() == "0" || newer.isUndefined())
        out() << "Resilio Sync " << current.toString() << " is up to date." << Qt::endl;
    else
        out() << "Resilio Sync " << cell(newer) << " is available (this is " << current.toString() << "). "
              << cell(v.value("url")) << Qt::endl;
    return 0;
}

int cmdShutdown(Ctx &c)
{
    if (!confirm(c, QStringLiteral("Stop Resilio Sync at %1? Syncing stops until it is started again.").arg(c.target.url)))
        return fail(QStringLiteral("not stopped"));
    if (!call(c, "shutdown", {{"force", boolText(c.has("force"))}}))
        return 1;
    out() << "Resilio Sync is stopping." << Qt::endl;
    return 0;
}

// password [--user NAME]: change the WebUI login, then the saved one.
int cmdPassword(Ctx &c)
{
    QJsonValue cred;
    if (!call(c, "credentials", {}, &cred))
        return 1;
    const QString user = c.args.value(0, cred.toObject().value("username").toString());
    if (c.args.isEmpty() && !c.has("yes"))
    {
        out() << "WebUI user \"" << user << "\", " << (cred.toObject().value("haspassword").toBool() ? "with" : "without")
              << " a password. To change it: synclensctl password [NEWUSER] -y" << Qt::endl;
        return 0;
    }
    if (c.target.password.isEmpty())
        return fail(QStringLiteral("the current password is needed; use a saved login, SYNCLENS_PASSWORD or --password-file"));
    const QString first = readSecret(QStringLiteral("New WebUI password: "));
    const QString second = readSecret(QStringLiteral("Again: "));
    if (first.isEmpty() || first != second)
        return fail(first.isEmpty() ? QStringLiteral("no password given") : QStringLiteral("the passwords differ"));
    if (!call(c, "setcred", {{"username", user}, {"oldpwd", c.target.password}, {"newpwd", first}}))
        return 1;
    saveLogin(c.target, user, first);
    out() << "WebUI login changed" << (c.target.instanceId.isEmpty() ? "." : ", and saved for SyncLens.") << Qt::endl;
    return 0;
}

// ---- identity and licence ------------------------------------------------------

int cmdIdentity(Ctx &c)
{
    if (c.has("device-link"))
    {
        if (!confirm(c, QStringLiteral("Create a link that adds a device to this identity? "
                                       "Anyone with it gets every folder of the identity.")))
            return fail(QStringLiteral("no link made"));
        QJsonValue value;
        if (!call(c, "connectdevicelink", {}, &value))
            return 1;
        out() << (value.isString() ? value.toString() : cell(value)) << Qt::endl;
        return 0;
    }
    QJsonValue identity, master;
    if (!call(c, "useridentity", {}, &identity) || !call(c, "getmasterfolder", {}, &master))
        return 1;
    QJsonObject all = identity.toObject();
    all.insert("identity", master);
    show(c, all);
    return 0;
}

// devices [--rename PEERID --name NAME]
int cmdDevices(Ctx &c)
{
    if (c.has("rename"))
    {
        if (c.args.size() != 1)
            return fail(QStringLiteral("usage: synclensctl devices --rename PEERID NEWNAME"));
        if (!call(c, "renamedevice", {{"peerid", c.opt("rename")}, {"name", c.args.first()}}))
            return 1;
        out() << "Renamed the device to \"" << c.args.first() << "\"." << Qt::endl;
        return 0;
    }
    QJsonValue value;
    if (!call(c, "getmfdevices", {}, &value))
        return 1;
    if (c.json)
    {
        show(c, value);
        return 0;
    }
    static const QStringList types = {"-", "always-on", "desktop", "mobile"};
    QList<QStringList> rows = {{"NAME", "TYPE", "ONLINE", "LAST SEEN", "VERSION", "FOLDERS", "SYNC USES", "FREE", "ID"}};
    for (const QJsonValue &v : value.toArray())
    {
        const QJsonObject d = v.toObject();
        int added = 0;
        const QJsonArray folders = d.value("folders").toArray();
        for (const QJsonValue &f : folders)
            added += f.toObject().value("added").toBool() ? 1 : 0;
        const bool online = d.value("online").toBool();
        rows.append({d.value("name").toString() + (d.value("self").toBool() ? " (this)" : ""),
                     types.value(d.value("devicetype").toInt(), QStringLiteral("?")), online ? "yes" : "no",
                     online ? QStringLiteral("now") : when(d.value("lastseen").toInteger()),
                     d.value("syncversion").toString(), QStringLiteral("%1 of %2").arg(added).arg(folders.size()),
                     humanSize(d.value("usedbysync").toDouble()), humanSize(d.value("freespace").toDouble()),
                     d.value("id").toString()});
    }
    printTable(rows);
    return 0;
}

int cmdLicense(Ctx &c)
{
    if (c.has("refresh") && !call(c, "forcechecklicense"))
        return 1;
    QJsonValue value;
    if (!call(c, "getlicenseinfo", {}, &value))
        return 1;
    if (c.json)
    {
        show(c, value);
        return 0;
    }
    static const QStringList types = {"none", "trial", "pro", "business", "family", "pro (lifetime)"};
    const QJsonObject l = value.toObject();
    const qint64 expires = l.value("expiration_date").toInteger();
    printTable({
        {"type", types.value(l.value("type").toInt(), QString::number(l.value("type").toInt()))},
        {"valid", l.value("valid").toBool() ? "yes" : "no"},
        {"owner", l.value("owner_name").toString() + " (" + l.value("owner_type").toString() + ")"},
        {"seats", QStringLiteral("%1 of %2").arg(l.value("users").toArray().size()).arg(l.value("max_seats").toInt())},
        {"bought", when(l.value("purchase_date").toInteger())},
        {"expires", expires >= 4102444800 ? QStringLiteral("never") : when(expires)},
    });
    return 0;
}

} // namespace

QList<Command> deviceCommands()
{
    const QString g = QStringLiteral("This device");
    return {
        {"status", g, "", "version, paused or running, load, speed, error counts", cmdStatus},
        {"info", g, "", "version, host, OS, user, install time", cmdInfo},
        {"settings", g, "[KEY=VALUE...]", "show or change general settings (devicename, dlrate, ...)", cmdSettings},
        {"advanced", g, "[NAME=VALUE...]", "show or change advanced settings (sync_trash_ttl, ...)", cmdAdvanced},
        {"proxy", g, "[KEY=VALUE...]", "show or change proxy settings", cmdProxy},
        {"scheduler", g, "[--enable|--disable] [--rules JSON]", "the speed-limit schedule", cmdScheduler},
        {"debug", g, "[on|off]", "debug logging", cmdDebug},
        {"stats", g, "[--reset]", "data moved, top speeds, connected peers", cmdStats},
        {"chart", g, "cpu|down|up | disk ID KIND [--minutes N]", "recent CPU, speed or disk load", cmdChart},
        {"disks", g, "", "disks Resilio uses, with load", cmdDisks},
        {"errors", g, "", "core errors and performance warnings", cmdErrors},
        {"history", g, "[--limit N] [--folder FOLDER]", "recent events, newest first", cmdHistory},
        {"events", g, "[--follow]", "wait for new events", cmdEvents},
        {"notifications", g, "[--delete ID]", "notifications, and dismissing one", cmdNotifications},
        {"requests", g, "", "devices waiting for approval to join a folder", cmdRequests},
        {"update", g, "[--install]", "whether a newer Resilio Sync exists", cmdUpdate},
        {"shutdown", g, "[--force]", "stop Resilio Sync (asks first)", cmdShutdown},
        {"password", g, "[NEWUSER] -y", "change the WebUI login, and the saved one", cmdPassword},
        {"identity", g, "[--device-link]", "this identity (key hidden); --device-link adds a device", cmdIdentity},
        {"devices", g, "[--rename PEERID NAME]", "devices linked to this identity", cmdDevices},
        {"license", g, "[--refresh]", "licence type, owner, seats, expiry", cmdLicense},
    };
}

} // namespace cli
