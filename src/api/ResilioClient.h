#pragma once

#include <QByteArray>
#include <QJsonDocument>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QString>
#include <QUrl>
#include <QUrlQuery>

// Client for the Resilio Sync WebUI's internal API: POST /gui/token.html for
// a token, then GET /gui/?token=...&action=.... The API is undocumented; the
// actions and their parameters come from the WebUI's own JavaScript, so a
// Resilio upgrade may change them. Calls block on a local event loop, which
// suits the CLI; the GUI should not call them from its main thread.
class ResilioClient
{
public:
    ResilioClient(const QString &guiUrl, const QString &username,
                  const QString &password, int timeoutMs = 15000);

    // Runs one action and returns its JSON reply. On failure returns a null
    // document and sets *error.
    QJsonDocument call(const QString &action, const QUrlQuery &params = {},
                       QString *error = nullptr);

    // The WebUI's /gui/ URL for any URL on the same server, e.g.
    // "http://127.0.0.1:8888" becomes "http://127.0.0.1:8888/gui/".
    static QUrl guiUrl(const QString &url);

    // What the last request ended with, for explaining a failure: the
    // network error (NoError on success) and the HTTP status (0 if none).
    QNetworkReply::NetworkError lastNetworkError() const { return m_lastError; }
    int lastHttpStatus() const { return m_lastStatus; }

private:
    bool fetchToken(QString *error);
    // Sends the request and waits for it. Sets *body and *status either way;
    // on failure returns false with *error set.
    bool send(const QUrl &url, bool post, QByteArray *body, int *status,
              QString *error);

    QNetworkAccessManager m_nam;
    QUrl m_gui;
    QByteArray m_auth;
    QString m_token;
    int m_timeoutMs;
    QNetworkReply::NetworkError m_lastError = QNetworkReply::NoError;
    int m_lastStatus = 0;
};
