#include "ResilioClient.h"

#include <QDateTime>
#include <QEventLoop>
#include <QJsonObject>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QRegularExpression>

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

QByteArray ResilioClient::send(const QUrl &url, bool post, int *status,
                               QString *error)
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
    const QByteArray body = reply->readAll();
    const bool ok = reply->error() == QNetworkReply::NoError;
    if (!ok)
    {
        // Not errorString(): it holds the URL, and with it the token.
        if (*status == 401)
            *error = QStringLiteral("authentication failed (HTTP 401)");
        else if (*status != 0)
            *error = QStringLiteral("HTTP %1: %2").arg(*status).arg(QString::fromUtf8(body).trimmed());
        else
            *error = reply->errorString();
    }
    reply->deleteLater();
    return ok ? body : QByteArray();
}

bool ResilioClient::fetchToken(QString *error)
{
    QUrl url = m_gui.resolved(QUrl(QStringLiteral("token.html")));
    url.setQuery(QStringLiteral("t=%1").arg(QDateTime::currentMSecsSinceEpoch()));
    int status = 0;
    const QByteArray body = send(url, true, &status, error);
    if (body.isNull())
        return false;

    // The reply is <html><div id='token' ...>TOKEN</div></html>.
    static const QRegularExpression re(QStringLiteral(">([^<]+)<"));
    const QRegularExpressionMatch m = re.match(QString::fromUtf8(body));
    if (!m.hasMatch())
    {
        *error = QStringLiteral("no token in the reply from %1").arg(url.toString());
        return false;
    }
    m_token = m.captured(1);
    return true;
}

QJsonDocument ResilioClient::call(const QString &action, const QUrlQuery &params,
                                  QString *error)
{
    QString scratch;
    QString &err = error ? *error : scratch;

    // A token can expire while the client lives, so fetch a fresh one and
    // retry once when the server rejects the request.
    for (int attempt = 0; attempt < 2; ++attempt)
    {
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
        const QByteArray body = send(url, false, &status, &err);
        if (body.isNull())
        {
            if (status == 400 && attempt == 0)
            {
                m_token.clear();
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
