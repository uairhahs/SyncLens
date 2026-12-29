// The WebUI API: every action the WebUI's own JavaScript calls, with its
// parameters, mapped from Resilio Sync 3.1.2's app.js. Calls and the `api`
// and `raw` commands.

#include "Cli.h"

#include <QJsonDocument>
#include <QNetworkReply>
#include <QUrlQuery>

namespace cli
{

namespace
{

using P = ActionParam;
constexpr bool req = true;
constexpr bool opt = false;

// Parameters several actions share.
const P pFolderId{"folderid", req, "folder id, as `folders` shows it"};
const P pId{"id", req, "folder id (or job id with isfolder=false)"};
const P pIsFolder{"isfolder", opt, "true for a folder (default), false for a file-sharing job"};
const P pWarning{"warning_id", req, "warning id, from `warnings`"};
const P pForce{"force", opt, "true to go ahead despite a warning Resilio would ask about"};
const P pSelective{"selectivesync", opt, "true to sync only the files you select (placeholders for the rest)"};

} // namespace

const QList<Action> &catalogue()
{
    static const QList<Action> actions = {
        // ---- folders ----
        {"getsyncfolders", "folders", Kind::Read, "folders",
         "List folders with state, peers, sizes, archive and errors.",
         {{"discovery", opt, "1 also lists folders shared with this identity but not connected here"}}},
        {"folderpref", "folders", Kind::Read, "prefs", "A folder's preferences.", {{"id", req, "folder id"}}},
        {"setfolderpref", "folders", Kind::Write, "prefs, pause, resume",
         "Change a folder's preferences. The WebUI sends them all at once.",
         {{"id", req, "folder id"},
          {"deletetotrash", opt, "keep deleted and overwritten files in .sync/Archive"},
          {"paused", opt, "pause syncing this folder"},
          {"stopped", opt, "stop the folder (no indexing either)"},
          {"relay", opt, "use the relay server when peers cannot connect directly"},
          {"searchlan", opt, "find peers on the LAN"},
          {"usetracker", opt, "find peers through the tracker"},
          {"usehosts", opt, "connect to the known hosts (see `hosts`)"},
          {"transferpriority", opt, "0 normal, higher first"},
          {"override", opt, "read-only folder: overwrite local changes with the source"}}},
        {"addsyncfolder", "folders", Kind::Write, "add",
         "Add a folder: new, or joined with a key. A new folder joins this identity on every device.",
         {{"path", req, "directory on this device"},
          {"secret", opt, "folder key to join; none creates a new folder"},
          {"encrypted", opt, "true for an encrypted folder"},
          pSelective, pForce,
          {"origin_id", opt, "folder id to add a local copy of (with permissions)"},
          {"permissions", opt, "2 read-only, 3 read-write, 4 owner, 5 encrypted"}}},
        {"addlink", "folders", Kind::Write, "add --link", "Join a folder from a share link.",
         {{"link", req, "share link"}, {"path", req, "directory on this device"}, pSelective, pForce}},
        {"adddisconnectedfolder", "folders", Kind::Write, "connect",
         "Connect a folder this identity has but this device does not.",
         {pFolderId, {"path", req, "directory on this device"}, pSelective, pForce}},
        {"getsuggestedpath", "folders", Kind::Read, "connect", "Where Resilio would put a folder by default.",
         {{"foldername", req, "folder name"}}},
        {"removefolder", "folders", Kind::Dangerous, "remove", "Disconnect a folder.",
         {pFolderId,
          {"deletedirectory", opt, "true also deletes its files on this device"},
          {"fromalldevices", opt, "true removes it from every device of this identity"}}},
        {"rescanfolder", "folders", Kind::Write, "rescan", "Rescan a folder for changes now.", {{"id", req, "folder id"}}},
        {"updatepath", "folders", Kind::Write, "move", "Point a folder at a new directory.",
         {pFolderId, {"newpath", req, "new directory"}, pForce}},
        {"setselectivesync", "folders", Kind::Write, "selective", "Turn selective sync on or off.",
         {pFolderId, {"selectivesync", req, "true or false"},
          {"clearfoldercontents", opt, "true, when turning it on, makes unselected files placeholders"}}},
        {"getfileslist", "folders", Kind::Read, "files", "Files and directories in a folder.",
         {pFolderId, {"path", opt, "directory inside the folder; empty for its top"}}},
        {"setfilemode", "folders", Kind::Write, "files --select/--unselect",
         "Select a file for download, or make it a placeholder (selective sync).",
         {pFolderId, {"path", req, "file or directory inside the folder"},
          {"selected", req, "true downloads it, false leaves a placeholder"},
          {"removefromall", opt, "true deletes it on every device, also when it is already gone here"}}},
        {"getsynclink", "folders", Kind::Write, "link", "Create a share link for a folder.",
         {pFolderId,
          {"permissions", opt, "2 read-only, 3 read-write, 4 owner"},
          {"timelimit", opt, "seconds until the link expires; 0 never"},
          {"clicklimit", opt, "uses before the link expires; 0 unlimited"},
          {"askapproval", opt, "true: approve each device that uses the link"},
          {"type", opt, "link type"}, {"linktype", opt, "link kind"},
          {"name", opt, "name shown to the receiver"}}},
        {"parselink", "folders", Kind::Read, "link --check", "Describe a share link: name, size, type.",
         {{"link", req, "share link"}}},
        {"secret", "folders", Kind::Read, "key",
         "Without secret: generate a new folder key. With secret: describe a key.",
         {{"secret", opt, "key to describe"}}},
        {"updatesecret", "folders", Kind::Dangerous, "", "Replace a folder's key. Other devices lose it.",
         {pFolderId, {"newsecret", req, "new key"}}},
        {"override", "folders", Kind::Dangerous, "", "Overwrite a read-only folder's local changes with the source.",
         {{"name", req, "folder name"}, {"secret", req, "folder key"}, {"override", req, "true or false"}}},
        {"knownhosts", "folders", Kind::Read, "hosts", "A folder's known hosts.", {pId, pIsFolder}},
        {"setknownhosts", "folders", Kind::Write, "hosts", "Set a folder's known hosts.",
         {pId, {"hosts", req, "comma-separated HOST:PORT list"}, pIsFolder}},
        {"queue", "folders", Kind::Read, "queue", "Files queued between this device and one peer.",
         {pId, {"peer", req, "peer id, from `peers`"}}},
        {"removepeer", "folders", Kind::Dangerous, "peers --remove", "Forget an offline peer of a folder.",
         {pId, {"peerid", req, "peer id"}, pIsFolder}},
        {"getwarninginfo", "folders", Kind::Read, "warnings", "Details of one folder warning.",
         {pId, pWarning, pIsFolder}},
        {"buildnosourcewarningtree", "folders", Kind::Read, "warnings",
         "Files no online peer has (the \"no source\" warning).", {pId, pWarning, pIsFolder}},
        {"ignorewarning", "folders", Kind::Write, "warnings --ignore", "Dismiss a folder warning.",
         {pId, pWarning, pIsFolder}},
        {"fixinvalidatedfiles", "folders", Kind::Write, "warnings --fix", "Re-sync files Resilio marked invalid.",
         {pId, {"path", req, "file inside the folder"}, pIsFolder}},
        {"ignoreinvalidatedfiles", "folders", Kind::Write, "warnings --ignore",
         "Keep invalidated files as they are.", {pId, pWarning, {"path", req, "file inside the folder"}, pIsFolder}},
        {"rechecklockedfiles", "folders", Kind::Write, "warnings --recheck", "Check locked files again.",
         {{"id", req, "folder id"}}},
        {"getarchivefilepath", "folders", Kind::Read, "",
         "Where an archived version of a file is kept.", {pFolderId, {"hash", req, "file hash"}}},
        {"getdir", "files", Kind::Read, "browse", "Directories under a path on the Resilio host.",
         {{"dir", req, "path"}}},
        {"getattr", "files", Kind::Read, "browse", "Whether a path is a directory, writable, and the space free.",
         {{"path", req, "path"}}},
        {"adddir", "files", Kind::Write, "mkdir", "Create a directory on the Resilio host.", {{"dir", req, "path"}}},
        {"getfoldersettings", "files", Kind::Read, "paths", "The default directory for new folders.", {}},
        {"getfoldersstoragepath", "files", Kind::Read, "paths", "Where folders added from links go.", {}},
        {"setfoldersstoragepath", "files", Kind::Write, "paths --folders", "Set where folders added from links go.",
         {{"path", req, "directory"}}},
        {"filejobpath", "files", Kind::Read, "paths", "Where received files go.", {}},
        {"setfilejobpath", "files", Kind::Write, "paths --files", "Set where received files go.",
         {{"path", req, "directory"}, {"show_always", opt, "ask each time"}}},

        // ---- file sharing jobs ----
        {"getsyncjobs", "jobs", Kind::Read, "jobs", "File-sharing jobs (files sent or received by link).", {}},
        {"addmasterjob", "jobs", Kind::Write, "jobs send", "Start a job to send files; returns its id.", {}},
        {"addpathtojob", "jobs", Kind::Write, "jobs send", "Add a file or directory to a send job.",
         {{"id", req, "job id"}, {"path", req, "file or directory"}}},
        {"commitmasterjob", "jobs", Kind::Write, "jobs send", "Finish a send job so it can be shared.",
         {{"id", req, "job id"}, {"way", req, "how it is shared (1 link)"}, {"bulk", req, "true for many files"}}},
        {"createjoblink", "jobs", Kind::Read, "jobs link", "A job's share link.", {{"id", req, "job id"}}},
        {"getsharedfiles", "jobs", Kind::Read, "jobs files", "The files in a job.", {{"id", req, "job id"}}},
        {"addslavejob", "jobs", Kind::Write, "jobs receive", "Receive files from a link.",
         {{"link", req, "share link"}, {"path", req, "directory to put them in"}}},
        {"setjobttl", "jobs", Kind::Write, "jobs ttl", "How long a job's link stays valid.",
         {{"id", req, "job id"}, {"ttl", req, "seconds"}}},
        {"jobpref", "jobs", Kind::Read, "jobs prefs", "A job's preferences.", {{"id", req, "job id"}}},
        {"setjobpref", "jobs", Kind::Write, "jobs prefs", "Change a job's preferences (as setfolderpref).",
         {{"id", req, "job id"}}},
        {"removejob", "jobs", Kind::Dangerous, "jobs remove", "Remove a job.", {{"id", req, "job id"}}},
        {"openjoblocation", "jobs", Kind::Internal, "", "Open a job's directory in the desktop's file manager.",
         {{"id", req, "job id"}}},

        // ---- this device ----
        {"version", "device", Kind::Read, "info, status", "Resilio Sync's version.", {}},
        {"getappinfo", "device", Kind::Read, "info", "Install time, branding, placeholders.", {}},
        {"getsysteminfo", "device", Kind::Read, "info", "Host name, OS, user, language.", {}},
        {"getstatuses", "device", Kind::Read, "status", "CPU, disk, speed, error and warning counts.", {}},
        {"pause", "device", Kind::Read, "status", "Whether syncing is paused, and by what.", {}},
        {"setpause", "device", Kind::Write, "pause, resume", "Pause or resume all syncing.",
         {{"value", req, "true pauses, false resumes"}}},
        {"settings", "device", Kind::Read, "settings", "General settings.", {}},
        {"setsettings", "device", Kind::Write, "settings", "Change general settings, one KEY=VALUE or more.",
         {{"devicename", opt, "this device's name"}, {"listeningport", opt, "peer port"},
          {"portmapping", opt, "UPnP / NAT-PMP"}, {"dlrate", opt, "download limit, KB/s; -1 none"},
          {"ulrate", opt, "upload limit, KB/s; -1 none"}, {"defaultsynclevel", opt, "0 disconnected, 1 connected, 2 sync all"},
          {"autostart", opt, "start at login"}, {"show_notifications", opt, "desktop notifications"},
          {"history_max_events", opt, "events kept in history"}, {"debug_logging", opt, "debug log"}}},
        {"advancedsettings", "device", Kind::Read, "advanced", "Advanced settings (name, value, type).", {}},
        {"setadvancedsettings", "device", Kind::Write, "advanced", "Change one advanced setting: NAME=VALUE.", {}},
        {"proxysettings", "device", Kind::Read, "proxy", "Proxy settings.", {}},
        {"setproxysettings", "device", Kind::Write, "proxy", "Change proxy settings.",
         {{"type", opt, "0 none, 1 SOCKS4, 2 SOCKS5, 3 HTTPS"}, {"addr", opt, "proxy host"}, {"port", opt, "proxy port"},
          {"need_auth", opt, "true when it needs a login"}, {"username", opt, ""}, {"password", opt, ""},
          {"proxy_resolve_hostnames", opt, "resolve names through the proxy"}}},
        {"getscheduler", "device", Kind::Read, "scheduler", "Speed-limit schedule.", {}},
        {"setscheduler", "device", Kind::Write, "scheduler", "Set the speed-limit schedule.",
         {{"enabled", req, "true or false"}, {"rules", req, "JSON array of rules, as getscheduler returns"}}},
        {"debugmode", "device", Kind::Read, "debug", "Whether debug logging is on.", {}},
        {"setdebugmode", "device", Kind::Write, "debug", "Turn debug logging on or off.", {{"value", req, "true or false"}}},
        {"getsessionstats", "device", Kind::Read, "stats", "Data moved this session and in total.", {}},
        {"resetsessionstats", "device", Kind::Write, "stats --reset", "Reset this session's counters.", {}},
        {"getpeersstat", "device", Kind::Read, "stats", "Connected peers with speed and connection type.", {}},
        {"getchartdata", "device", Kind::Read, "chart", "CPU or speed over time.",
         {{"type", req, "0 CPU, 1 download, 2 upload"}, {"from", req, "epoch seconds"}, {"to", opt, "epoch seconds; 0 now"}}},
        {"getdiskchartdata", "device", Kind::Read, "chart", "A disk's load over time.",
         {{"type", req, "0 load, 1 queue, 2 read, 3 write, 4 jobs"}, {"id", req, "disk id, from `disks`"},
          {"from", req, "epoch seconds"}, {"to", opt, "epoch seconds; 0 now"}}},
        {"getdisksinfo", "device", Kind::Read, "disks", "Disks Resilio uses, with load.", {}},
        {"getcoreerrors", "device", Kind::Read, "errors", "Errors Resilio's core reports.", {}},
        {"getperformancewarnings", "device", Kind::Read, "errors", "Performance warnings.", {}},
        {"history", "device", Kind::Read, "history", "Recent events, newest first.",
         {{"start", opt, "offset"}, {"length", opt, "how many"}, {"order", opt, "sort order"}}},
        {"events", "device", Kind::Read, "events", "Wait up to 30 s for new events (long poll).", {}},
        {"getnotifications", "device", Kind::Read, "notifications", "Notifications.", {}},
        {"deletenotification", "device", Kind::Write, "notifications --delete", "Dismiss a notification.",
         {{"id", req, "notification id"}}},
        {"getpendingrequests", "device", Kind::Read, "requests", "Devices waiting for approval to join a folder.", {}},
        {"setuserpermission", "device", Kind::Dangerous, "", "Change a user's access to a managed folder.",
         {{"userid", req, "user id"}, {"folderid", req, "folder id"}, {"access", req, "permission level"}}},
        {"checknewversion", "device", Kind::Read, "update", "Whether a newer Resilio Sync exists.", {}},
        {"checkforupdate", "device", Kind::Write, "update --install", "Check for an update and install it.", {}},
        {"shutdown", "device", Kind::Dangerous, "shutdown", "Stop Resilio Sync.", {{"force", opt, "true skips waiting"}}},
        {"credentials", "device", Kind::Read, "password", "The WebUI's user name, and whether it has a password.", {}},
        {"setcred", "device", Kind::Dangerous, "password", "Change the WebUI login.",
         {{"username", req, "user name"}, {"oldpwd", req, "current password"}, {"newpwd", req, "new password"}}},
        {"runcommand", "device", Kind::Dangerous, "", "Run a Resilio command key (a btsync command link).",
         {{"cmd", req, "command"}}},
        {"setemail", "device", Kind::Write, "", "Register an e-mail address with Resilio.",
         {{"email", req, "address"}, {"target", req, "what for"}}},

        // ---- identity and linked devices ----
        {"useridentity", "identity", Kind::Read, "identity", "This identity: user and device name.", {{"id", opt, "user id"}}},
        {"getmasterfolder", "identity", Kind::Read, "identity", "Identity link state; includes the identity key.", {}},
        {"getmfdevices", "identity", Kind::Read, "devices", "Devices linked to this identity, with their folders.", {}},
        {"renamedevice", "identity", Kind::Write, "devices --rename", "Rename a linked device.",
         {{"name", req, "new name"}, {"peerid", req, "device id"}}},
        {"connectdevicelink", "identity", Kind::Dangerous, "identity --device-link",
         "A link that adds another device to this identity.", {}},
        {"setmfsecret", "identity", Kind::Dangerous, "", "Link this device to an identity by its key.",
         {{"secret", req, "identity key"}}},
        {"disconnectmf", "identity", Kind::Dangerous, "", "Unlink this device from its identity.", {}},

        // ---- licence ----
        {"getlicenseinfo", "license", Kind::Read, "license", "Licence type, owner, seats, expiry.", {}},
        {"forcechecklicense", "license", Kind::Write, "license --refresh", "Check the licence with Resilio again.", {}},
        {"generatelicenselink", "license", Kind::Dangerous, "", "A link that applies this licence elsewhere.", {}},
        {"applylicenselink", "license", Kind::Dangerous, "", "Apply a licence from a link.", {{"link", req, "licence link"}}},
        {"applylicensefile", "license", Kind::Dangerous, "", "Apply a licence from a .btskey file.", {{"path", req, "file"}}},
        {"reclaimlicenseuser", "license", Kind::Dangerous, "", "Free a licence seat.", {{"userid", req, "user id"}}},
        {"removeprolicense", "license", Kind::Dangerous, "", "Remove the Pro licence from this device.", {}},
        {"starttrialperiod", "license", Kind::Write, "", "Start a Pro trial.", {{"server", opt, "true"}}},
        {"setforceexpirelicense", "license", Kind::Internal, "", "Testing aid in the WebUI.", {}},

        // ---- the WebUI's own bookkeeping ----
        {"getwebuicontext", "webui", Kind::Internal, "", "Context for the WebUI's file tree.", {}},
        {"licenseagreed", "webui", Kind::Internal, "", "Terms accepted, first-run state.", {}},
        {"accept", "webui", Kind::Internal, "", "Accept the terms (first run), optionally setting the login.",
         {{"setcred", opt, "1"}, {"username", opt, ""}, {"oldpwd", opt, ""}, {"newpwd", opt, ""}}},
        {"cancel", "webui", Kind::Internal, "", "Decline the terms (first run).", {}},
        {"localstorage", "webui", Kind::Internal, "", "The WebUI's saved view state.", {}},
        {"setlocalstorage", "webui", Kind::Internal, "", "Save the WebUI's view state.", {{"value", req, "JSON"}}},
        {"mdlocalstorage", "webui", Kind::Internal, "", "The WebUI's saved state for linked devices.", {}},
        {"setmdlocalstorage", "webui", Kind::Internal, "", "Save it.", {{"value", req, "JSON"}}},
        {"userlang", "webui", Kind::Internal, "", "The WebUI's language.", {}},
        {"setuserlang", "webui", Kind::Internal, "", "Set the WebUI's language.", {{"value", req, "language code"}}},
        {"usertheme", "webui", Kind::Internal, "", "The WebUI's theme.", {}},
        {"setusertheme", "webui", Kind::Internal, "", "Set the WebUI's theme.", {{"value", req, "theme number"}}},
        {"onlinkadded", "webui", Kind::Internal, "", "Tells Resilio a link was handled.",
         {{"link", req, ""}, {"added", req, ""}, {"reason", opt, ""}}},
        {"sendstat", "webui", Kind::Internal, "", "Usage statistics sent to Resilio.",
         {{"eventname", req, ""}, {"eventaction", req, ""}, {"is_link_event", opt, ""}, {"extra", opt, ""}}},
        {"stubaction", "webui", Kind::Internal, "", "Placeholder; does nothing.", {}},
    };
    return actions;
}

const Action *findAction(const QString &name)
{
    for (const Action &a : catalogue())
        if (name == QLatin1String(a.name))
            return &a;
    return nullptr;
}

// ---- calls -------------------------------------------------------------------

namespace
{

QUrlQuery toQuery(const Params &params)
{
    QUrlQuery q;
    for (const auto &kv : params)
        q.addQueryItem(kv.first, kv.second);
    return q;
}

// An error the reply reports itself: {"error": N} or {"value": {"error": N}}.
QString replyError(const QJsonObject &reply)
{
    auto describe = [](const QJsonObject &o) -> QString {
        const QJsonValue e = o.value("error");
        const QString message = o.value("message").toString();
        if (e.isString() && !e.toString().isEmpty())
            return e.toString();
        if (e.isDouble() && e.toInt() != 0)
            return message.isEmpty() ? QStringLiteral("error %1").arg(e.toInt())
                                     : QStringLiteral("%1 (error %2)").arg(message).arg(e.toInt());
        return {};
    };
    QString e = describe(reply);
    if (e.isEmpty() && reply.value("value").isObject())
        e = describe(reply.value("value").toObject());
    return e;
}

} // namespace

bool call(Ctx &c, const QString &action, const Params &params, QJsonValue *value, QJsonObject *reply)
{
    QString error;
    const QJsonDocument doc = c.client.call(action, toQuery(params), &error);
    if (doc.isNull())
    {
        fail(error);
        return false;
    }
    const QJsonObject o = doc.object();
    const QString e = replyError(o);
    if (!e.isEmpty())
    {
        fail(QStringLiteral("Resilio refused %1: %2").arg(action, e));
        return false;
    }
    if (reply)
        *reply = o;
    if (value)
    {
        if (doc.isArray())
            *value = doc.array();
        else if (o.contains("value"))
            *value = o.value("value");
        else
        {
            QJsonObject rest = o;
            rest.remove("status");
            *value = rest;
        }
    }
    return true;
}

void show(Ctx &c, QJsonValue value)
{
    int hidden = 0;
    if (!c.showSecrets)
        hidden = redact(&value);
    printValue(value, c.json);
    if (hidden)
        err() << "(" << hidden << (hidden == 1 ? " secret" : " secrets")
              << " hidden; --show-secrets shows them)" << Qt::endl;
}

int callAndPrint(Ctx &c, const QString &action, const Params &params)
{
    QJsonValue value;
    if (!call(c, action, params, &value))
        return 1;
    show(c, value);
    return 0;
}

bool confirm(const Ctx &c, const QString &prompt)
{
    if (c.has("yes"))
        return true;
    err() << prompt << " [y/N] ";
    err().flush();
    QTextStream in(stdin);
    const QString answer = in.readLine().trimmed().toLower();
    return answer == "y" || answer == "yes";
}

// ---- api and raw ---------------------------------------------------------------

namespace
{

QString kindName(Kind k)
{
    switch (k)
    {
    case Kind::Read:
        return QStringLiteral("read");
    case Kind::Write:
        return QStringLiteral("write");
    case Kind::Dangerous:
        return QStringLiteral("DANGER");
    case Kind::Internal:
        return QStringLiteral("internal");
    }
    return {};
}

// api [ACTION | GROUP]: the catalogue, or one action in detail.
int cmdApi(Ctx &c)
{
    if (c.args.size() > 1)
        return fail(QStringLiteral("api takes at most one action or group"));
    const QString want = c.args.value(0);
    if (const Action *a = want.isEmpty() ? nullptr : findAction(want))
    {
        out() << a->name << "  (" << a->group << ", " << kindName(a->kind) << ")\n  " << a->summary << '\n';
        if (*a->command)
            out() << "  command: synclensctl " << a->command << '\n';
        else if (a->kind != Kind::Internal)
            out() << "  command: none; call it with `synclensctl raw " << a->name << " KEY=VALUE...`\n";
        if (!a->params.isEmpty())
        {
            out() << "  parameters:\n";
            QList<QStringList> rows;
            for (const ActionParam &p : a->params)
                rows.append({QStringLiteral("    ") + p.name, p.required ? "required" : "optional", p.help});
            out().flush();
            printTable(rows);
        }
        out().flush();
        return 0;
    }

    QList<QStringList> rows = {{"ACTION", "GROUP", "KIND", "COMMAND", "PARAMETERS"}};
    int shown = 0;
    for (const Action &a : catalogue())
    {
        if (!want.isEmpty() && want != QLatin1String(a.group))
            continue;
        if (want.isEmpty() && a.kind == Kind::Internal && !c.has("all"))
            continue;
        QStringList params;
        for (const ActionParam &p : a.params)
            params.append(p.required ? QString::fromLatin1(p.name) : '[' + QString::fromLatin1(p.name) + ']');
        rows.append({a.name, a.group, kindName(a.kind), *a.command ? a.command : "raw", params.join(' ')});
        ++shown;
    }
    if (!shown)
        return fail(QStringLiteral("no action or group \"%1\" (groups: folders files jobs device "
                                   "identity license webui)").arg(want));
    if (c.json)
    {
        QJsonArray list;
        for (const Action &a : catalogue())
        {
            QJsonArray params;
            for (const ActionParam &p : a.params)
                params.append(QJsonObject{{"name", p.name}, {"required", p.required}, {"help", p.help}});
            list.append(QJsonObject{{"action", a.name}, {"group", a.group}, {"kind", kindName(a.kind).toLower()},
                                    {"command", a.command}, {"summary", a.summary}, {"params", params}});
        }
        printJson(list);
        return 0;
    }
    printTable(rows);
    if (want.isEmpty() && !c.has("all"))
        out() << "\nThe WebUI's own bookkeeping actions are left out; --all lists them too.\n"
                 "`synclensctl api ACTION` describes one.\n";
    out().flush();
    return 0;
}

// raw ACTION [KEY=VALUE ...]: any action, reply printed as JSON.
int cmdRaw(Ctx &c)
{
    if (c.args.isEmpty())
        return fail(QStringLiteral("raw needs an action, e.g. raw getsyncfolders (see `api`)"));
    const QString action = c.args.first();
    Params params;
    for (const QString &kv : c.args.mid(1))
    {
        const qsizetype eq = kv.indexOf('=');
        if (eq < 1)
            return fail(QStringLiteral("expected KEY=VALUE, got \"%1\"").arg(kv));
        params.push_back({kv.left(eq), kv.mid(eq + 1)});
    }
    if (const Action *a = findAction(action))
    {
        // setsettings and setadvancedsettings take any setting name.
        const bool anyKey = action == "setsettings" || action == "setadvancedsettings";
        for (const auto &kv : std::as_const(params))
        {
            const bool known = std::any_of(a->params.cbegin(), a->params.cend(),
                                           [&](const ActionParam &p) { return kv.first == QLatin1String(p.name); });
            if (!known && !anyKey)
                err() << "synclensctl: note: the WebUI never sends \"" << kv.first << "\" to " << action
                      << " (see `api " << action << "`)" << Qt::endl;
        }
        for (const ActionParam &p : a->params)
            if (p.required && std::none_of(params.cbegin(), params.cend(),
                                           [&](const auto &kv) { return kv.first == QLatin1String(p.name); }))
                err() << "synclensctl: note: " << action << " usually needs " << p.name << Qt::endl;
    }
    else
    {
        err() << "synclensctl: note: \"" << action << "\" is not an action the WebUI uses (see `api`)" << Qt::endl;
    }

    QString error;
    const QJsonDocument doc = c.client.call(action, toQuery(params), &error);
    if (doc.isNull())
        return fail(error);
    QJsonValue v = doc.isArray() ? QJsonValue(doc.array()) : QJsonValue(doc.object());
    const int hidden = c.showSecrets ? 0 : redact(&v);
    printJson(v);
    if (hidden)
        err() << "(" << hidden << (hidden == 1 ? " secret" : " secrets")
              << " hidden; --show-secrets shows them)" << Qt::endl;
    return 0;
}

} // namespace

QList<Command> apiCommands()
{
    return {
        {"api", "API", "[ACTION | GROUP]", "every WebUI API action, its parameters and the command for it", cmdApi},
        {"raw", "API", "ACTION [KEY=VALUE...]", "run any action, print its JSON (secrets hidden)", cmdRaw},
    };
}

} // namespace cli
