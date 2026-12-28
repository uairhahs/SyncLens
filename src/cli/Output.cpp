#include "Cli.h"

#include <QDateTime>
#include <QJsonDocument>
#include <QSet>

#include <cstdio>

namespace cli
{

QTextStream &out()
{
    static QTextStream s(stdout);
    return s;
}

QTextStream &err()
{
    static QTextStream s(stderr);
    return s;
}

int fail(const QString &message)
{
    err() << "synclensctl: " << message << Qt::endl;
    return 1;
}

void printTable(const QList<QStringList> &rows)
{
    if (rows.isEmpty())
        return;
    qsizetype columns = 0;
    for (const QStringList &row : rows)
        columns = qMax(columns, row.size());
    QList<qsizetype> width(columns, 0);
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
        out() << line << '\n';
    }
    out().flush();
}

void printJson(const QJsonValue &value)
{
    QJsonDocument doc;
    if (value.isArray())
        doc = QJsonDocument(value.toArray());
    else if (value.isObject())
        doc = QJsonDocument(value.toObject());
    else
    {
        // QJsonDocument holds only objects and arrays; wrap and unwrap.
        const QByteArray wrapped = QJsonDocument(QJsonArray{value}).toJson(QJsonDocument::Compact);
        out() << wrapped.mid(1, wrapped.size() - 2) << '\n';
        out().flush();
        return;
    }
    out() << doc.toJson(QJsonDocument::Indented);
    out().flush();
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

QString cell(const QJsonValue &value)
{
    switch (value.type())
    {
    case QJsonValue::String:
        return value.toString();
    case QJsonValue::Bool:
        return value.toBool() ? QStringLiteral("true") : QStringLiteral("false");
    case QJsonValue::Double:
    {
        const double d = value.toDouble();
        return d == double(qint64(d)) ? QString::number(qint64(d)) : QString::number(d);
    }
    case QJsonValue::Null:
    case QJsonValue::Undefined:
        return QStringLiteral("-");
    case QJsonValue::Array:
        return QString::fromUtf8(QJsonDocument(value.toArray()).toJson(QJsonDocument::Compact));
    case QJsonValue::Object:
        return QString::fromUtf8(QJsonDocument(value.toObject()).toJson(QJsonDocument::Compact));
    }
    return {};
}

namespace
{

// Keys whose values are folder keys, identity keys or passwords. A reply
// shows a password field only when one is set, so an empty value stays.
bool isSecretKey(const QString &key)
{
    static const QSet<QString> keys = {
        QStringLiteral("secret"),       QStringLiteral("readonlysecret"),
        QStringLiteral("readwritesecret"), QStringLiteral("encryptedsecret"),
        QStringLiteral("newsecret"),    QStringLiteral("password"),
        QStringLiteral("pwd"),          QStringLiteral("newpwd"),
        QStringLiteral("oldpwd"),       QStringLiteral("key"),
    };
    return keys.contains(key.toLower());
}

int redactIn(QJsonValue *value)
{
    int hidden = 0;
    if (value->isObject())
    {
        QJsonObject o = value->toObject();
        for (auto it = o.begin(); it != o.end(); ++it)
        {
            if (isSecretKey(it.key()) && it.value().isString() && !it.value().toString().isEmpty())
            {
                it.value() = QStringLiteral("<hidden>");
                ++hidden;
                continue;
            }
            QJsonValue inner = it.value();
            const int n = redactIn(&inner);
            if (n)
            {
                it.value() = inner;
                hidden += n;
            }
        }
        *value = o;
    }
    else if (value->isArray())
    {
        QJsonArray a = value->toArray();
        for (qsizetype i = 0; i < a.size(); ++i)
        {
            QJsonValue inner = a[i];
            const int n = redactIn(&inner);
            if (n)
            {
                a[i] = inner;
                hidden += n;
            }
        }
        *value = a;
    }
    return hidden;
}

} // namespace

int redact(QJsonValue *value)
{
    return redactIn(value);
}

void printValue(const QJsonValue &value, bool json)
{
    if (json)
    {
        printJson(value);
        return;
    }
    if (value.isObject())
    {
        const QJsonObject o = value.toObject();
        if (o.isEmpty())
        {
            out() << "(empty)" << Qt::endl;
            return;
        }
        QList<QStringList> rows;
        for (auto it = o.begin(); it != o.end(); ++it)
            rows.append({it.key(), cell(it.value())});
        printTable(rows);
        return;
    }
    if (value.isArray())
    {
        const QJsonArray a = value.toArray();
        if (a.isEmpty())
        {
            out() << "(none)" << Qt::endl;
            return;
        }
        if (!a.first().isObject())
        {
            for (const QJsonValue &v : a)
                out() << cell(v) << '\n';
            out().flush();
            return;
        }
        // Columns in the order they first appear.
        QStringList columns;
        for (const QJsonValue &v : a)
            for (const QString &k : v.toObject().keys())
                if (!columns.contains(k))
                    columns.append(k);
        QList<QStringList> rows;
        QStringList header;
        for (const QString &k : std::as_const(columns))
            header.append(k.toUpper());
        rows.append(header);
        for (const QJsonValue &v : a)
        {
            const QJsonObject o = v.toObject();
            QStringList row;
            for (const QString &k : std::as_const(columns))
                row.append(o.contains(k) ? cell(o.value(k)) : QStringLiteral("-"));
            rows.append(row);
        }
        printTable(rows);
        return;
    }
    out() << cell(value) << Qt::endl;
}

bool parseBool(const QString &text, bool *ok)
{
    const QString t = text.trimmed().toLower();
    *ok = true;
    if (t == "on" || t == "true" || t == "yes" || t == "1")
        return true;
    if (t == "off" || t == "false" || t == "no" || t == "0")
        return false;
    *ok = false;
    return false;
}

} // namespace cli
