#include "UpdateInstaller.h"
#include "UpdateChecker.h"

#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QProcess>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QTextStream>
#include <QUrl>

static constexpr const char *kReleaseDownload =
    "https://github.com/uairhahs/SyncLens/releases/download/";

UpdateInstaller::UpdateInstaller(QObject *parent)
    : QObject(parent)
{
    m_exe = QFileInfo(QCoreApplication::applicationFilePath()).canonicalFilePath();

    // The per-user install records every file it put down, the binary first.
    const QString filesList =
        QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) +
        QStringLiteral("/synclens/installed-files");
    bool userInstall = false;
    QFile list(filesList);
    if (list.open(QIODevice::ReadOnly | QIODevice::Text))
    {
        QTextStream in(&list);
        while (!in.atEnd())
        {
            const QString path = in.readLine().trimmed();
            if (!path.isEmpty() && QFileInfo(path).canonicalFilePath() == m_exe)
            {
                userInstall = true;
                break;
            }
        }
    }

    if (m_exe.startsWith(QLatin1String("/nix/store/")))
        m_reason = tr("This copy was installed with Nix; update it through Nix.");
    else if (userInstall)
        m_kind = Kind::User;
    else if (m_exe == QLatin1String("/usr/bin/synclens") &&
             !QStandardPaths::findExecutable(QStringLiteral("pacman")).isEmpty())
    {
        if (QStandardPaths::findExecutable(QStringLiteral("pkexec")).isEmpty())
            m_reason = tr("Updating the Arch package from SyncLens needs pkexec (polkit).");
        else
            m_kind = Kind::Arch;
    }
    else
        m_reason = tr("This copy was not installed by the install script.");

    if (m_kind != Kind::Unsupported &&
        QStandardPaths::findExecutable(QStringLiteral("bash")).isEmpty())
    {
        m_kind = Kind::Unsupported;
        m_reason = tr("Updating needs bash.");
    }
}

UpdateInstaller::~UpdateInstaller()
{
    if (m_proc)
    {
        m_proc->kill();
        m_proc->waitForFinished(1000);
    }
    delete m_tmp;
}

void UpdateInstaller::install(const QString &version)
{
    if (m_running || !canInstall())
        return;
    m_running = true;
    m_log.clear();

    const QString tag = QStringLiteral("v") + version;
    const QUrl url(QString::fromLatin1(kReleaseDownload) + tag + QStringLiteral("/install.sh"));
    emit output(tr("Downloading the installer for %1").arg(tag));

    QNetworkRequest request(url);
    request.setHeader(QNetworkRequest::UserAgentHeader,
                      QStringLiteral("SyncLens/") + UpdateChecker::currentVersion());
    request.setTransferTimeout(30000);
    QNetworkReply *reply = m_nam.get(request);
    connect(reply, &QNetworkReply::finished, this, [this, reply, version]()
            {
        reply->deleteLater();
        if (reply->error() != QNetworkReply::NoError)
        {
            finish(false, tr("Could not download the installer: %1").arg(reply->errorString()));
            return;
        }
        runScript(version, reply->readAll()); });
}

void UpdateInstaller::runScript(const QString &version, const QByteArray &script)
{
    // Installers from before 0.3.0 prompt on a terminal the app doesn't have.
    if (!script.startsWith("#!") || !script.contains("ASSUME_YES"))
    {
        finish(false, tr("The %1 release has no installer SyncLens can run. "
                         "Update from a terminal instead.")
                          .arg(version));
        return;
    }

    delete m_tmp;
    m_tmp = new QTemporaryDir();
    const QString path = m_tmp->filePath(QStringLiteral("install.sh"));
    QFile file(path);
    if (!m_tmp->isValid() || !file.open(QIODevice::WriteOnly) || file.write(script) != script.size())
    {
        finish(false, tr("Could not save the installer to a temporary folder."));
        return;
    }
    file.close();

    QStringList args{path, QStringLiteral("--version"), QStringLiteral("v") + version,
                     QStringLiteral("--yes"), QStringLiteral("--no-restart")};
    if (m_kind == Kind::User)
        args << QStringLiteral("--user");

    m_proc = new QProcess(this);
    m_proc->setProcessChannelMode(QProcess::MergedChannels);
    m_proc->setWorkingDirectory(m_tmp->path());
    // No terminal, so the script uses pkexec rather than sudo.
    m_proc->setStandardInputFile(QProcess::nullDevice());
    connect(m_proc, &QProcess::readyReadStandardOutput, this, [this]()
            {
        const QString text = QString::fromUtf8(m_proc->readAllStandardOutput());
        m_log += text;
        // curl's progress bar redraws with carriage returns; skip it.
        for (const QString &line : text.split(QLatin1Char('\n'), Qt::SkipEmptyParts))
        {
            const QString shown = line.section(QLatin1Char('\r'), -1).trimmed();
            if (!shown.isEmpty() && !shown.startsWith(QLatin1Char('#')))
                emit output(shown);
        } });
    connect(m_proc, &QProcess::finished, this, [this](int code, QProcess::ExitStatus status)
            {
        m_proc->deleteLater();
        const bool ok = status == QProcess::NormalExit && code == 0;
        finish(ok, ok ? QString() : tr("The installer failed (exit code %1).").arg(code)); });
    connect(m_proc, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error)
            {
        if (error == QProcess::FailedToStart)
        {
            m_proc->deleteLater();
            finish(false, tr("Could not start the installer."));
        } });
    m_proc->start(QStandardPaths::findExecutable(QStringLiteral("bash")), args);
}

void UpdateInstaller::finish(bool ok, const QString &message)
{
    if (!m_running)
        return;
    m_running = false;
    if (!message.isEmpty())
        m_log = message + QStringLiteral("\n\n") + m_log;
    emit finished(ok, m_log.trimmed());
}

void UpdateInstaller::restartApp()
{
    // Running as the user service: let systemd stop this copy and start the
    // new one.
    QProcess show;
    show.start(QStringLiteral("systemctl"),
               {QStringLiteral("--user"), QStringLiteral("show"), QStringLiteral("-p"),
                QStringLiteral("MainPID"), QStringLiteral("--value"),
                QStringLiteral("synclens.service")});
    if (show.waitForFinished(3000) &&
        show.readAllStandardOutput().trimmed().toLongLong() == QCoreApplication::applicationPid())
    {
        QProcess::startDetached(QStringLiteral("systemctl"),
                                {QStringLiteral("--user"), QStringLiteral("daemon-reload")});
        if (QProcess::startDetached(QStringLiteral("systemctl"),
                                    {QStringLiteral("--user"), QStringLiteral("restart"),
                                     QStringLiteral("synclens.service")}))
            return;
    }

    // Otherwise start the new binary once this one has gone, so it doesn't
    // find this copy running and hand over to it.
    const QString waitThenRun = QStringLiteral(
        "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"");
    QProcess::startDetached(QStringLiteral("/bin/sh"),
                            {QStringLiteral("-c"), waitThenRun, QStringLiteral("sh"),
                             QString::number(QCoreApplication::applicationPid()), m_exe});
    QCoreApplication::quit();
}
