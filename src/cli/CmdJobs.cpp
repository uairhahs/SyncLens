// File-sharing jobs: files sent or received by link, outside sync folders.

#include "Cli.h"

#include <QFileInfo>

namespace cli
{

namespace
{

QString jobId(const QJsonObject &job)
{
    const QJsonValue id = job.contains("id") ? job.value("id") : job.value("jobid");
    return id.isString() ? id.toString() : QString::number(id.toInteger());
}

int listJobs(Ctx &c)
{
    QJsonValue value;
    if (!call(c, "getsyncjobs", {}, &value))
        return 1;
    const QJsonArray jobs = value.toObject().value("jobs").toArray();
    if (c.json)
    {
        show(c, jobs);
        return 0;
    }
    if (jobs.isEmpty())
    {
        out() << "No file-sharing jobs." << Qt::endl;
        return 0;
    }
    QList<QStringList> rows = {{"NAME", "DIRECTION", "FILES", "SIZE", "PROGRESS", "ADDED", "ID"}};
    for (const QJsonValue &v : jobs)
    {
        const QJsonObject j = v.toObject();
        rows.append({j.value("name").toString(), j.value("is_owner").toBool() ? "send" : "receive",
                     QString::number(j.value("files").toInteger()), humanSize(j.value("size").toDouble()),
                     QString::number(j.value("down_status").toInt()) + "%", when(j.value("date_added").toInteger()),
                     jobId(j)});
    }
    printTable(rows);
    return 0;
}

// jobs send PATH...: a send job holding these files, and its link.
int sendJob(Ctx &c, const QStringList &paths)
{
    if (paths.isEmpty())
        return fail(QStringLiteral("usage: synclensctl jobs send PATH..."));
    QJsonValue value;
    if (!call(c, "addmasterjob", {}, &value))
        return 1;
    const QJsonObject o = value.toObject();
    const QString id = o.contains("id") ? cell(o.value("id")) : cell(value);
    for (const QString &path : paths)
    {
        const QString full = c.has("url") ? path : QFileInfo(path).absoluteFilePath();
        if (!call(c, "addpathtojob", {{"id", id}, {"path", full}}))
        {
            call(c, "removejob", {{"id", id}});
            return 1;
        }
    }
    if (!call(c, "commitmasterjob", {{"id", id}, {"way", "1"}, {"bulk", paths.size() > 1 ? "true" : "false"}}))
        return 1;
    QJsonValue link;
    if (!call(c, "createjoblink", {{"id", id}}, &link))
        return 1;
    const QString text = link.isString() ? link.toString() : cell(link.toObject().value("link"));
    out() << "Job " << id << ": " << (text.isEmpty() ? cell(link) : text) << Qt::endl;
    return 0;
}

int jobsCommand(Ctx &c)
{
    if (c.args.isEmpty())
        return listJobs(c);
    const QString sub = c.args.first();
    const QStringList rest = c.args.mid(1);
    auto need = [&](qsizetype n, const char *usage) {
        if (rest.size() == n)
            return true;
        fail(QStringLiteral("usage: synclensctl jobs %1").arg(QLatin1String(usage)));
        return false;
    };
    if (sub == "send")
        return sendJob(c, rest);
    if (sub == "receive")
    {
        if (!need(2, "receive LINK DIR"))
            return 1;
        if (!call(c, "addslavejob", {{"link", rest[0]}, {"path", rest[1]}}))
            return 1;
        out() << "Receiving into " << rest[1] << "." << Qt::endl;
        return 0;
    }
    if (sub == "link")
    {
        if (!need(1, "link ID"))
            return 1;
        QJsonValue link;
        if (!call(c, "createjoblink", {{"id", rest[0]}}, &link))
            return 1;
        out() << (link.isString() ? link.toString() : cell(link)) << Qt::endl;
        return 0;
    }
    if (sub == "files")
        return need(1, "files ID") ? callAndPrint(c, "getsharedfiles", {{"id", rest[0]}}) : 1;
    if (sub == "ttl")
    {
        if (!need(2, "ttl ID SECONDS"))
            return 1;
        if (!call(c, "setjobttl", {{"id", rest[0]}, {"ttl", rest[1]}}))
            return 1;
        out() << "Job " << rest[0] << "'s link now lasts " << rest[1] << " seconds." << Qt::endl;
        return 0;
    }
    if (sub == "prefs")
        return need(1, "prefs ID") ? callAndPrint(c, "jobpref", {{"id", rest[0]}}) : 1;
    if (sub == "remove")
    {
        if (!need(1, "remove ID"))
            return 1;
        if (!confirm(c, QStringLiteral("Remove job %1?").arg(rest[0])))
            return fail(QStringLiteral("not removed"));
        if (!call(c, "removejob", {{"id", rest[0]}}))
            return 1;
        out() << "Removed job " << rest[0] << "." << Qt::endl;
        return 0;
    }
    return fail(QStringLiteral("unknown jobs command \"%1\" (send, receive, link, files, ttl, prefs, remove)").arg(sub));
}

} // namespace

QList<Command> jobCommands()
{
    return {
        {"jobs", "File sharing", "[send PATH... | receive LINK DIR | link|files|prefs|remove ID | ttl ID S]",
         "files sent or received by link, outside sync folders", jobsCommand},
    };
}

} // namespace cli
