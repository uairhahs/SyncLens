#include "WebViewHost.h"
#include "settings/CredentialStore.h"
#include "fs/FileBridge.h"
#include "fs/LocalResilio.h"

#include <QWebEngineView>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineScriptCollection>
#include <QMetaObject>
#include <QStackedWidget>
#include <QLabel>
#include <QPushButton>
#include <QVBoxLayout>
#include <QFormLayout>
#include <QLineEdit>
#include <QDialogButtonBox>
#include <QDialog>
#include <QAuthenticator>
#include <QUrl>
#include <QFrame>
#include <QCheckBox>
#include <QDesktopServices>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QTimer>
#include <QWebChannel>

namespace
{

bool sameOrigin(const QUrl &a, const QUrl &b)
{
    return a.scheme() == b.scheme() &&
           a.host().compare(b.host(), Qt::CaseInsensitive) == 0 &&
           a.port(-1) == b.port(-1);
}

// Hands a link to the desktop: http(s) to the browser, mailto to the mail
// client. Anything else (file:, javascript:, custom schemes) is dropped.
bool openExternally(const QUrl &url)
{
    const QString scheme = url.scheme();
    if (scheme != QLatin1String("http") && scheme != QLatin1String("https") &&
        scheme != QLatin1String("mailto"))
        return false;
    QDesktopServices::openUrl(url);
    return true;
}

// The page a window.open() or target=_blank link gets. It is never shown:
// its first real navigation goes to the desktop, then it is deleted.
class ExternalLinkPage : public QWebEnginePage
{
public:
    using QWebEnginePage::QWebEnginePage;

protected:
    bool acceptNavigationRequest(const QUrl &url, NavigationType, bool isMainFrame) override
    {
        if (!isMainFrame || url.isEmpty() || url.scheme() == QLatin1String("about"))
            return true;
        openExternally(url);
        deleteLater();
        return false;
    }
};

// The WebUI's page. In its desktop mode the WebUI asks the host to open links
// (btasync.openurl); in browser mode it uses window.open and plain links,
// which a bare QWebEnginePage drops. Links that leave the instance, and new
// windows, open on the desktop instead.
class SyncLensPage : public QWebEnginePage
{
public:
    SyncLensPage(QWebEngineProfile *profile, const QString *instanceUrl, QObject *parent)
        : QWebEnginePage(profile, parent), m_instanceUrl(instanceUrl) {}

protected:
    bool acceptNavigationRequest(const QUrl &url, NavigationType type, bool isMainFrame) override
    {
        if (url.scheme() == QLatin1String("mailto"))
        {
            openExternally(url);
            return false;
        }
        if (isMainFrame && type == NavigationTypeLinkClicked &&
            !sameOrigin(url, QUrl(*m_instanceUrl)))
        {
            openExternally(url);
            return false;
        }
        return QWebEnginePage::acceptNavigationRequest(url, type, isMainFrame);
    }

    QWebEnginePage *createWindow(WebWindowType) override
    {
        auto *popup = new ExternalLinkPage(profile(), this);
        // A popup that never navigates (one Chromium blocked, say) is not
        // kept until the page closes.
        QTimer::singleShot(60000, popup, &QObject::deleteLater);
        return popup;
    }

private:
    const QString *m_instanceUrl; // WebViewHost::m_currentUrl, which outlives the page
};

} // namespace

WebViewHost::WebViewHost(const QString &profileId, QWidget *parent)
    : QWidget(parent)
{
    // ---- Destruction-order guarantee ----------------------------------------
    // Qt deletes children in FIFO order (first added, first deleted).
    // Required order for QtWebEngine: view first, page second, profile last.
    // We achieve this by adding m_stack (parent of the view) to the children
    // list BEFORE m_profile (parent of the page).  Profile is created last so
    // it sits later in the children list and is therefore deleted last.
    // -------------------------------------------------------------------------

    // 1. Stack and view: must be destroyed FIRST.
    m_stack = new QStackedWidget(this); // children[0]

    m_webView = new QWebEngineView(m_stack);

    // Offline / error page (also a stack child, destroyed together with m_stack).
    m_offlinePage = new QWidget(m_stack);
    auto *offlineLayout = new QVBoxLayout(m_offlinePage);
    offlineLayout->setAlignment(Qt::AlignCenter);

    m_offlineLabel = new QLabel(m_offlinePage);
    m_offlineLabel->setAlignment(Qt::AlignCenter);
    m_offlineLabel->setWordWrap(true);

    m_reconnectButton = new QPushButton(tr("Reconnect"), m_offlinePage);
    connect(m_reconnectButton, &QPushButton::clicked,
            this, &WebViewHost::reconnectRequested);

    offlineLayout->addWidget(m_offlineLabel);
    offlineLayout->addSpacing(12);
    offlineLayout->addWidget(m_reconnectButton);

    m_stack->addWidget(m_webView);
    m_stack->addWidget(m_offlinePage);

    // 2. Profile and page: must be destroyed LAST.
    // Profile stores cookies in:
    //   ~/.local/share/<OrgName>/<AppName>/QtWebEngine/<profileId>/
    // Each Sync instance gets its own profile, so sessions are fully isolated.
    m_profile = new QWebEngineProfile(profileId, this); // children[1]
    m_profile->setPersistentCookiesPolicy(
        QWebEngineProfile::ForcePersistentCookies);

    // Created after the profile, so it is deleted after every page.
    m_fileBridge = new FileBridge([this]()
                                  { return fileIntegrationAllowed(); },
                                  this, this);
    connect(m_fileBridge, &FileBridge::notificationRequested,
            this, &WebViewHost::notificationRequested);

    createPage();

    m_fileRequestTimer = new QTimer(this);
    m_fileRequestTimer->setInterval(500);
    connect(m_fileRequestTimer, &QTimer::timeout, this, [this]()
            {
        if (++m_fileRequestTries > 120)
        {
            m_fileRequestTimer->stop();
            qWarning("SyncLens: gave up on a file manager request: the WebUI did not start, "
                     "or Resilio Sync is not running on this computer");
            return;
        }
        m_page->runJavaScript(m_fileRequestScript, QWebEngineScript::MainWorld,
                              [this](const QVariant &done)
                              {
                                  if (done.toBool())
                                      m_fileRequestTimer->stop();
                              }); });

    auto *rootLayout = new QVBoxLayout(this);
    rootLayout->setContentsMargins(0, 0, 0, 0);
    rootLayout->addWidget(m_stack);
}

void WebViewHost::createPage()
{
    // Page is parented to the profile; the view uses setPage() and does NOT
    // take ownership.  When profile is eventually destroyed it deletes the page.
    // A new page gets a new renderer process, which is what reconnect() needs.
    m_page = new SyncLensPage(m_profile, &m_currentUrl, m_profile);
    m_webView->setPage(m_page);

    // Each page has its own channel, deleted with it. It is attached to the
    // page only while file integration is on.
    m_channel = new QWebChannel(m_page);
    m_channel->registerObject(QStringLiteral("synclensFs"), m_fileBridge);
    if (m_fileIntegration)
        m_page->setWebChannel(m_channel, QWebEngineScript::MainWorld);

    connect(m_page, &QWebEnginePage::authenticationRequired,
            this, &WebViewHost::onAuthRequired);
    connect(m_page, &QWebEnginePage::renderProcessTerminated,
            this, &WebViewHost::onRenderProcessTerminated);
    // Covers in-page navigations and redirects, not only loadUrl().
    connect(m_page, &QWebEnginePage::loadStarted, this, [this]()
            {
        m_triedStored = false;
        m_authCancelled = false;
        updateFileIntegration(); });
}

void WebViewHost::reconnect()
{
    QWebEnginePage *old = m_page;
    updateFileIntegration();
    createPage();
    // Detached from the view by setPage(); delete once Qt is done with it.
    old->deleteLater();
    if (!m_currentUrl.isEmpty())
        loadUrl(m_currentUrl);
}

void WebViewHost::onRenderProcessTerminated(QWebEnginePage::RenderProcessTerminationStatus status,
                                             int exitCode)
{
    Q_UNUSED(exitCode);
    // Normal termination happens while a page is being replaced; anything
    // else (crash, kill, OOM) leaves a blank view, so start a fresh renderer.
    if (status != QWebEnginePage::NormalTerminationStatus)
        QMetaObject::invokeMethod(this, &WebViewHost::reconnect, Qt::QueuedConnection);
}

void WebViewHost::setThemeScript(const QString &source)
{
    static const QString kName = QStringLiteral("synclens-theme");
    QWebEngineScriptCollection *scripts = m_profile->scripts();
    const QList<QWebEngineScript> old = scripts->find(kName);
    for (const QWebEngineScript &s : old)
        scripts->remove(s);

    // Isolated world: shares the DOM and stylesheets with the WebUI but not
    // its JavaScript globals, so neither side can break the other.
    QWebEngineScript script;
    script.setName(kName);
    script.setSourceCode(source);
    script.setInjectionPoint(QWebEngineScript::DocumentCreation);
    script.setWorldId(QWebEngineScript::ApplicationWorld);
    script.setRunsOnSubFrames(false);
    scripts->insert(script);

    m_page->runJavaScript(source, QWebEngineScript::ApplicationWorld);
}

void WebViewHost::loadUrl(const QString &url)
{
    m_triedStored = false;
    m_authCancelled = false;
    m_currentUrl = url;
    updateFileIntegration();
    m_webView->setUrl(QUrl(url));
}

void WebViewHost::setUrl(const QString &url)
{
    m_currentUrl = url;
}

void WebViewHost::runFileRequest(const QString &action, const QString &path)
{
    // The id lets the page ignore a repeat of a request it already ran.
    const QJsonArray args{action, path, ++m_fileRequestId};
    m_fileRequestScript =
        QStringLiteral("window.__synclensRequest ? window.__synclensRequest.apply(null, %1) : false")
            .arg(QString::fromUtf8(QJsonDocument(args).toJson(QJsonDocument::Compact)));
    m_fileRequestTries = 0;
    m_fileRequestTimer->start();
}

QString WebViewHost::fileIntegrationScript()
{
    // qwebchannel.js ships inside Qt WebChannel. Both scripts share one
    // function scope, so QWebChannel does not become a page global.
    static const QString source = []() -> QString
    {
        QFile channel(QStringLiteral(":/qtwebchannel/qwebchannel.js"));
        QFile bridge(QStringLiteral(":/fs/fs-bridge.js"));
        if (!channel.open(QIODevice::ReadOnly) || !bridge.open(QIODevice::ReadOnly))
        {
            qWarning("SyncLens: file manager integration unavailable: "
                     "qwebchannel.js or fs-bridge.js not found");
            return {};
        }
        return QStringLiteral("(function () {\n%1\n%2\n})();")
            .arg(QString::fromUtf8(channel.readAll()), QString::fromUtf8(bridge.readAll()));
    }();
    return source;
}

bool WebViewHost::fileIntegrationAllowed() const
{
    return m_fileIntegration && sameOrigin(m_page->url(), QUrl(m_currentUrl)) &&
           LocalResilio::isServedLocally(QUrl(m_currentUrl));
}

void WebViewHost::updateFileIntegration()
{
    QString reason;
    const bool local = !m_currentUrl.isEmpty() &&
                       !fileIntegrationScript().isEmpty() &&
                       LocalResilio::isServedLocally(QUrl(m_currentUrl), &reason);
    if (local == m_fileIntegration && m_fileIntegrationChecked)
        return;
    m_fileIntegrationChecked = true;
    m_fileIntegration = local;

    static const QString kName = QStringLiteral("synclens-fs");
    QWebEngineScriptCollection *scripts = m_profile->scripts();
    const QList<QWebEngineScript> old = scripts->find(kName);
    for (const QWebEngineScript &s : old)
        scripts->remove(s);

    if (local)
    {
        // Main world: it needs the WebUI's own objects (app.folders and the
        // views), unlike the theme script.
        QWebEngineScript script;
        script.setName(kName);
        script.setSourceCode(fileIntegrationScript());
        script.setInjectionPoint(QWebEngineScript::DocumentCreation);
        script.setWorldId(QWebEngineScript::MainWorld);
        script.setRunsOnSubFrames(false);
        scripts->insert(script);
        m_page->setWebChannel(m_channel, QWebEngineScript::MainWorld);
        qInfo("SyncLens: file manager integration on for %s", qPrintable(m_currentUrl));
    }
    else
    {
        m_page->setWebChannel(nullptr);
        qInfo("SyncLens: file manager integration off for %s: %s",
              qPrintable(m_currentUrl), qPrintable(reason));
    }
}

void WebViewHost::showOfflinePage(const QString &message)
{
    m_offlineLabel->setText(message);
    m_stack->setCurrentWidget(m_offlinePage);
}

void WebViewHost::showWebView()
{
    m_stack->setCurrentWidget(m_webView);
}

QString WebViewHost::credentialKey(const QUrl &requestUrl) const
{
    const QUrl instance(m_currentUrl);
    const bool sameOrigin =
        requestUrl.scheme() == instance.scheme() &&
        requestUrl.host().compare(instance.host(), Qt::CaseInsensitive) == 0 &&
        requestUrl.port(-1) == instance.port(-1);
    if (sameOrigin && !m_currentUrl.isEmpty())
        return m_currentUrl;
    // Different origin (e.g. a redirect to another host): key by that origin
    // so the instance's password is never sent there.
    return requestUrl.adjusted(QUrl::RemovePath | QUrl::RemoveQuery |
                               QUrl::RemoveFragment | QUrl::RemoveUserInfo)
        .toString();
}

void WebViewHost::onAuthRequired(const QUrl &requestUrl, QAuthenticator *authenticator)
{
    const QString urlKey = credentialKey(requestUrl);

    // Offer stored credentials silently once per navigation.
    if (!m_triedStored)
    {
        m_triedStored = true;
        const Credential stored = CredentialStore::load(urlKey);
        if (stored.valid)
        {
            authenticator->setUser(stored.username);
            authenticator->setPassword(stored.password);
            return; // Qt will retry the request with these credentials.
        }
    }

    // The user already declined for this navigation: fail quietly instead of
    // stacking a dialog per sub-resource.
    if (m_authCancelled)
        return;

    // Stored credentials were absent or rejected. They are kept until the
    // user signs in again (save overwrites them) or unticks "Remember", so a
    // transient challenge can't wipe a working password.
    const Credential hint = CredentialStore::load(urlKey); // username hint even in fallback mode

    // ---- Dialog -------------------------------------------------------------
    QDialog dlg(window());
    dlg.setWindowTitle("SyncLens");
    dlg.setWindowFlags(dlg.windowFlags() & ~Qt::WindowContextHelpButtonHint);
    dlg.setMinimumWidth(360);

    auto *root = new QVBoxLayout(&dlg);
    root->setSpacing(0);
    root->setContentsMargins(0, 0, 0, 0);

    // Header banner
    auto *header = new QWidget(&dlg);
    header->setStyleSheet("background: #1a1a2e; padding: 0;");
    auto *headerLayout = new QVBoxLayout(header);
    headerLayout->setContentsMargins(24, 20, 24, 20);
    headerLayout->setSpacing(4);

    auto *appLabel = new QLabel("SyncLens", header);
    appLabel->setStyleSheet("color: #ffffff; font-size: 18px; font-weight: bold;"
                            " background: transparent;");
    auto *hostLabel = new QLabel(tr("Connecting to %1").arg(requestUrl.host()), header);
    hostLabel->setStyleSheet("color: #8888aa; font-size: 12px; background: transparent;");

    headerLayout->addWidget(appLabel);
    headerLayout->addWidget(hostLabel);
    root->addWidget(header);

    // Form
    auto *body = new QWidget(&dlg);
    auto *bodyLayout = new QVBoxLayout(body);
    bodyLayout->setContentsMargins(24, 20, 24, 20);
    bodyLayout->setSpacing(12);

    auto *userEdit = new QLineEdit(body);
    userEdit->setPlaceholderText(tr("Username"));
    userEdit->setMinimumHeight(36);
    if (!hint.username.isEmpty())
        userEdit->setText(hint.username);

    auto *passEdit = new QLineEdit(body);
    passEdit->setPlaceholderText(tr("Password"));
    passEdit->setEchoMode(QLineEdit::Password);
    passEdit->setMinimumHeight(36);

    // Only show "Remember" checkbox when a secret backend is available.
    QCheckBox *rememberCheck = nullptr;
    if (CredentialStore::backendAvailable())
    {
        rememberCheck = new QCheckBox(tr("Remember password"), body);
        rememberCheck->setChecked(true);
    }

    auto *buttons = new QDialogButtonBox(
        QDialogButtonBox::Ok | QDialogButtonBox::Cancel, body);
    buttons->button(QDialogButtonBox::Ok)->setText(tr("Sign In"));
    buttons->button(QDialogButtonBox::Ok)->setMinimumHeight(34);
    connect(buttons, &QDialogButtonBox::accepted, &dlg, &QDialog::accept);
    connect(buttons, &QDialogButtonBox::rejected, &dlg, &QDialog::reject);

    connect(userEdit, &QLineEdit::returnPressed, passEdit,
            QOverload<>::of(&QWidget::setFocus));
    connect(passEdit, &QLineEdit::returnPressed, &dlg, &QDialog::accept);

    bodyLayout->addWidget(userEdit);
    bodyLayout->addWidget(passEdit);
    if (rememberCheck)
        bodyLayout->addWidget(rememberCheck);
    bodyLayout->addSpacing(4);
    bodyLayout->addWidget(buttons);
    root->addWidget(body);

    (hint.username.isEmpty() ? userEdit : passEdit)->setFocus();

    if (dlg.exec() == QDialog::Accepted)
    {
        const QString user = userEdit->text();
        const QString pass = passEdit->text();
        authenticator->setUser(user);
        authenticator->setPassword(pass);

        const bool shouldSave = !rememberCheck || rememberCheck->isChecked();
        if (shouldSave)
            CredentialStore::save(urlKey, user, pass);
        else
            CredentialStore::clear(urlKey);
    }
    else
    {
        // Authenticator stays empty, so a single ERR_FAILED, no loop.
        m_authCancelled = true;
    }
}
