// Which instance a call goes to, its login, and explaining a failed call.

#include "Cli.h"
#include "settings/CredentialStore.h"
#include "settings/SettingsManager.h"

#include <QDir>
#include <QFile>
#include <QHostAddress>
#include <QJsonDocument>
#include <QNetworkReply>
#include <QRegularExpression>
#include <QUrl>

namespace cli
{

namespace
{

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
    const QStringList entries =
        QDir(QStringLiteral("/proc")).entryList(QDir::Dirs | QDir::NoDotAndDotDot);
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
            const QJsonObject webui =
                QJsonDocument::fromJson(f.readAll()).object().value("webui").toObject();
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
        const QString url =
            QStringLiteral("%1://%2:%3/gui/").arg(https ? "https" : "http", host, port);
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
        out() << "Instance \"" << inst.name << "\" is already at " << newUrl << "." << Qt::endl;
        return 0;
    }

    QList<InstanceConfig> list = settings.instances();
    for (InstanceConfig &cfg : list)
        if (cfg.id == inst.id)
            cfg.url = newUrl;
    settings.setInstances(list);

    const Credential login = savedLogin(oldUrl);
    const bool moveLogin = login.valid && sameHost(oldUrl, newUrl);
    QString loginNote;
    if (moveLogin)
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
    out() << "Instance \"" << inst.name << "\" now at " << newUrl << " (was " << oldUrl << "); "
          << loginNote << "." << Qt::endl;
    out() << "Restart SyncLens if it is running, so it opens the new URL." << Qt::endl;

    Target target{newUrl, QString(), QString(), inst.id, inst.name, QString()};
    if (moveLogin)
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
    out() << "Checked: Resilio Sync " << doc.object().value("value").toString()
          << " answers there." << Qt::endl;
    return 0;
}

} // namespace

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
        QFile f;
        const QString path = p.value("password-file");
        const bool ok = path == "-" ? f.open(stdin, QIODevice::ReadOnly)
                                    : (f.setFileName(path), f.open(QIODevice::ReadOnly));
        if (!ok)
        {
            *error = QStringLiteral("cannot read %1: %2").arg(path, f.errorString());
            return false;
        }
        t->password = QString::fromUtf8(f.readLine()).trimmed();
        t->loginSource = QStringLiteral("--password-file");
    }
    else if (saved.valid && t->username == saved.username)
    {
        t->password = saved.password;
        t->loginSource = QStringLiteral("saved");
    }
    return true;
}

void saveLogin(const Target &t, const QString &username, const QString &password)
{
    if (t.instanceId.isEmpty())
        return;
    SettingsManager settings;
    InstanceConfig inst;
    QString error;
    if (findInstance(settings, t.instanceId, &inst, &error))
        CredentialStore::save(inst.url, username, password);
}

void explainFailure(const ResilioClient &client, const Target &t)
{
    const int status = client.lastHttpStatus();
    const QNetworkReply::NetworkError netError = client.lastNetworkError();
    if (netError == QNetworkReply::NoError || (status != 0 && status != 401))
        return;

    const QString gui = ResilioClient::guiUrl(t.url).toString();
    err() << "  instance: "
          << (t.instanceName.isEmpty() ? QStringLiteral("none") : '"' + t.instanceName + '"')
          << " at " << gui << '\n';

    if (status == 401)
    {
        if (t.loginSource == QStringLiteral("saved"))
        {
            err() << "  Its saved login was refused. Log in again in SyncLens, or pass --user with\n"
                     "  SYNCLENS_PASSWORD or --password-file.\n";
        }
        else if (!t.loginSource.isEmpty())
        {
            err() << "  The password from " << t.loginSource << " was refused for user \""
                  << t.username << "\".\n";
        }
        else
        {
            QList<InstanceConfig> lenders;
            SettingsManager settings;
            for (const InstanceConfig &cfg : settings.instances())
                if (cfg.id != t.instanceId && sameHost(cfg.url, t.url) && savedLogin(cfg.url).valid)
                    lenders.append(cfg);
            err() << "  There is no saved login for this URL";
            for (const InstanceConfig &cfg : std::as_const(lenders))
                err() << ".\n  Instance \"" << cfg.name << "\" (" << cfg.url
                      << ") on the same host has one; to use it here, add\n    --instance "
                      << shellQuote(cfg.name);
            if (!lenders.isEmpty())
                err() << '\n';
            else
                err() << ". Pass --user with SYNCLENS_PASSWORD or --password-file,\n"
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
            err() << "  No other Resilio Sync WebUI found on this computer (no rslsync process\n"
                     "  this user can read). Is Resilio Sync running?\n";
        }
        else
        {
            err() << "  Resilio Sync on this computer serves its WebUI at " << found.join(", ")
                  << ".\n";
            if (!t.instanceName.isEmpty())
                err() << "  To point the instance there:\n    synclensctl instances set-url "
                      << shellQuote(t.instanceName) << ' ' << found.first() << '\n';
            else
                err() << "  Pass --url " << found.first() << " instead.\n";
        }
    }
    err().flush();
}

int cmdInstances(const QStringList &args)
{
    if (args.isEmpty())
        return cmdListInstances();
    if (args.first() == "set-url")
        return cmdSetUrl(args.mid(1));
    return fail(QStringLiteral("unknown instances command \"%1\" (see --help)").arg(args.first()));
}

} // namespace cli
