#include "ResilioClient.h"

#include <QDateTime>
#include <QEventLoop>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QRandomGenerator>
#include <QRegularExpression>
#include <QThread>

ResilioClient::ResilioClient(const QString &guiUrl, const QString &username,
                             const QString &password, int timeoutMs)
    : m_gui(ResilioClient::guiUrl(guiUrl)), m_timeoutMs(timeoutMs)
{
    // Basic auth sent up front, so no 401 round trip per request. The
    // default cookie jar keeps the GUID cookie the token is bound to.
    if (!username.isEmpty() || !password.isEmpty())
        m_auth = "Basic " + (username + ':' + password).toUtf8().toBase64();
}

QUrl ResilioClient::guiUrl(const QString &url)
{
    QUrl u = QUrl::fromUserInput(url);
    u.setPath(QStringLiteral("/gui/"));
    u.setQuery(QString());
    u.setFragment(QString());
    return u;
}

bool ResilioClient::send(const QUrl &url, bool post, QByteArray *body,
                         int *status, QString *error)
{
    QNetworkRequest request(url);
    request.setTransferTimeout(m_timeoutMs);
    if (!m_auth.isEmpty())
        request.setRawHeader("Authorization", m_auth);

    QNetworkReply *reply = post ? m_nam.post(request, QByteArray())
                                : m_nam.get(request);
    QEventLoop loop;
    QObject::connect(reply, &QNetworkReply::finished, &loop, &QEventLoop::quit);
    loop.exec();

    *status = reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
    *body = reply->readAll();
    m_lastError = reply->error();
    m_lastStatus = *status;
    const bool ok = reply->error() == QNetworkReply::NoError;
    if (!ok)
    {
        // Not errorString() for HTTP errors: it holds the URL, and with it
        // the token.
        if (*status == 401)
            *error = QStringLiteral("authentication failed (HTTP 401)");
        else if (*status != 0)
        {
            // Resilio puts its reason in {"error": "..."}; show just that.
            const QJsonValue reason = QJsonDocument::fromJson(*body).object().value("error");
            *error = QStringLiteral("HTTP %1: %2")
                         .arg(*status)
                         .arg(reason.isString() ? reason.toString()
                                                : QString::fromUtf8(*body).trimmed());
        }
        else if (reply->error() == QNetworkReply::OperationCanceledError ||
                 reply->error() == QNetworkReply::TimeoutError)
            *error = QStringLiteral("no reply from %1 after %2 s")
                         .arg(url.host()).arg(m_timeoutMs / 1000);
        else
            *error = reply->errorString();
        if (!m_token.isEmpty())
            error->replace(m_token, QStringLiteral("<token>"));
    }
    reply->deleteLater();
    return ok;
}

bool ResilioClient::fetchToken(QString *error)
{
    QUrl url = m_gui.resolved(QUrl(QStringLiteral("token.html")));
    url.setQuery(QStringLiteral("t=%1").arg(QDateTime::currentMSecsSinceEpoch()));
    int status = 0;
    QByteArray body;
    if (!send(url, true, &body, &status, error))
        return false;

    // The reply is <html><div id='token' ...>TOKEN</div></html>.
    static const QRegularExpression re(
        QStringLiteral("id=['\"]token['\"][^>]*>([^<]+)<"));
    const QRegularExpressionMatch m = re.match(QString::fromUtf8(body));
    m_token = m.hasMatch() ? m.captured(1).trimmed() : QString();
    if (m_token.isEmpty())
    {
        *error = QStringLiteral("no token in the reply from %1").arg(url.toString());
        return false;
    }
    return true;
}

QJsonDocument ResilioClient::call(const QString &action, const QUrlQuery &params,
                                  QString *error)
{
    QString scratch;
    QString &err = error ? *error : scratch;

    // Fetch a fresh token and retry when the server rejects this one: it can
    // expire while the client lives, and Resilio keeps only a few at a time,
    // so clients running at once push out each other's. The random wait lets
    // them take turns. Only a rejected token is retried: other errors may
    // come from an action that already did something.
    constexpr int maxAttempts = 8;
    for (int attempt = 0; attempt < maxAttempts; ++attempt)
    {
        if (attempt > 1)
            QThread::msleep(QRandomGenerator::global()->bounded(50, 200 * attempt));
        if (m_token.isEmpty() && !fetchToken(&err))
            return {};

        // Built by hand: QUrlQuery leaves '+' as is, which the server would
        // read as a space in a key or a path.
        QList<QPair<QString, QString>> items = {
            {QStringLiteral("token"), m_token},
            {QStringLiteral("action"), action},
        };
        items += params.queryItems(QUrl::FullyDecoded);
        items.append({QStringLiteral("t"),
                      QString::number(QDateTime::currentMSecsSinceEpoch())});
        QStringList parts;
        for (const auto &item : std::as_const(items))
            parts.append(QString::fromLatin1(QUrl::toPercentEncoding(item.first) + '=' +
                                             QUrl::toPercentEncoding(item.second)));
        QUrl url = m_gui;
        url.setQuery(parts.join('&'), QUrl::TolerantMode);

        int status = 0;
        QByteArray body;
        if (!send(url, false, &body, &status, &err))
        {
            // A rejected token is HTTP 400 with this plain-text body; an
            // unknown action is a 400 with a JSON body.
            if (status == 400 && body.trimmed() == "invalid request" &&
                attempt + 1 < maxAttempts)
            {
                m_token.clear();
                err.clear();
                continue;
            }
            return {};
        }

        QJsonParseError parseError;
        const QJsonDocument doc = QJsonDocument::fromJson(body, &parseError);
        if (doc.isNull())
        {
            err = QStringLiteral("invalid JSON from action %1: %2")
                      .arg(action, parseError.errorString());
            return {};
        }
        return doc;
    }
    return {};
}
