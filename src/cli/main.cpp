// synclensctl: command-line access to a Resilio Sync instance through the
// WebUI's API, using the instances and credentials saved by SyncLens.
//
// The commands live in Cmd*.cpp, one file per area; Api.cpp holds the map of
// every action the WebUI uses (`synclensctl api`).

#include "Cli.h"

#include <QCoreApplication>

#include <algorithm>

using namespace cli;

namespace
{

QList<Command> allCommands()
{
    QList<Command> all;
    all << folderCommands() << jobCommands() << deviceCommands() << apiCommands();
    return all;
}

QString helpText(const QList<Command> &commands)
{
    QString text = QStringLiteral("Query and manage a Resilio Sync instance through its WebUI API.\n");
    auto line = [&](const QString &name, const QString &usage, const QString &summary) {
        const QString head = QStringLiteral("%1 %2").arg(name, usage).trimmed();
        text += head.size() <= 32 ? QStringLiteral("  %1%2\n").arg(head.leftJustified(34), summary)
                                  : QStringLiteral("  %1\n  %2%3\n").arg(head, QString(34, ' '), summary);
    };
    text += QStringLiteral("\nInstances:\n");
    line("instances", "", "instances saved in SyncLens, and whether each has a login");
    line("instances set-url", "INSTANCE URL", "move an instance to a new WebUI URL and check it");
    QString group;
    for (const Command &cmd : commands)
    {
        if (cmd.group != group)
        {
            group = cmd.group;
            text += '\n' + group + ":\n";
        }
        line(cmd.name, cmd.usage, cmd.summary);
    }
    text += QStringLiteral(
        "\nFOLDER is a name, path or id as `folders` shows it. Commands print a table;\n"
        "--json prints the reply instead. Keys, links and passwords in replies are\n"
        "hidden unless --show-secrets is given. `api` lists every action the WebUI\n"
        "uses, so `raw` reaches anything the commands do not cover.\n"
        "\n"
        "Credentials: SyncLens's saved login for the instance, or --user with\n"
        "SYNCLENS_PASSWORD or --password-file (- reads standard input). --url with\n"
        "--instance reaches the instance at another URL with its saved login, if the\n"
        "host is the same.");
    return text;
}

} // namespace

int main(int argc, char *argv[])
{
    QCoreApplication app(argc, argv);
    QCoreApplication::setApplicationName(QStringLiteral("synclensctl"));
    QCoreApplication::setApplicationVersion(QStringLiteral(SYNCLENS_VERSION));

    const QList<Command> commands = allCommands();
    QCommandLineParser p;
    p.setApplicationDescription(helpText(commands));
    p.addHelpOption();
    p.addVersionOption();
    p.addOptions({
        // where and how
        {{"i", "instance"}, "SyncLens instance, by name or id (default: SyncLens's default).", "name"},
        {{"u", "url"}, "WebUI URL, instead of a saved instance's (with --instance, keeps its login on the same host).", "url"},
        {"user", "WebUI username.", "name"},
        {"password-file", "Read the WebUI password from this file (- for standard input).", "path"},
        {"json", "Print the reply as JSON instead of a table."},
        {"show-secrets", "Do not hide keys, links and passwords in replies."},
        {{"y", "yes"}, "Do not ask for confirmation."},
        // folders
        {"days", "stale: days without a peer before it counts (default 30).", "n", "30"},
        {"root", "stale: also list directories under this server path that are not synced.", "dir"},
        {"delete-files", "remove: also delete the folder's files on this device."},
        {"all-devices", "remove, files --unselect: act on every device (deletes the files there)."},
        {"key", "add: join the folder with this key (- reads it from standard input).", "key"},
        {"link", "add: join the folder from this share link (- reads standard input).", "link"},
        {"selective", "add, connect: selective sync (placeholders for unselected files)."},
        {"force", "add, connect, move: go ahead despite a warning; shutdown: do not wait."},
        {"clear", "selective: make unselected files placeholders; hosts: remove all."},
        {"select", "files: download PATH."},
        {"unselect", "files: make PATH a placeholder."},
        {"permissions", "link: ro (default), rw or owner.", "level"},
        {"expires", "link: days until it expires (default never).", "days"},
        {"uses", "link: uses before it expires (default unlimited).", "n"},
        {"approve", "link: approve each device that uses it."},
        {"check", "link: describe this share link instead of making one.", "link"},
        {"remove", "peers: forget this peer.", "peerid"},
        {"ignore", "warnings: dismiss warning ID."},
        {"path", "warnings --ignore: the invalidated file to keep.", "path"},
        {"fix", "warnings: re-sync this invalidated file.", "path"},
        {"recheck", "warnings: check locked files again."},
        {"folders", "paths: where folders added from links go.", "dir"},
        {"files", "paths: where received files go.", "dir"},
        // device
        {"reset", "stats: reset this session's counters."},
        {"minutes", "chart: how far back (default 10).", "n"},
        {"limit", "history: how many events (default 20).", "n"},
        {"folder", "history: only this folder's events.", "folder"},
        {"follow", "events: keep waiting for more."},
        {"delete", "notifications: dismiss this one.", "id"},
        {"install", "update: install it now."},
        {"enable", "scheduler: turn the schedule on."},
        {"disable", "scheduler: turn the schedule off."},
        {"rules", "scheduler: the rules, as a JSON array.", "json"},
        {"rename", "devices: rename the device with this peer id to NAME.", "peerid"},
        {"device-link", "identity: create a link that adds a device to this identity."},
        {"refresh", "license: check the licence with Resilio again."},
        {"all", "api: also list the WebUI's own bookkeeping actions."},
    });
    p.addPositionalArgument("command", "Command to run (see above).");
    p.process(app);

    const QStringList args = p.positionalArguments();
    if (args.isEmpty())
        p.showHelp(1);
    const QString name = args.first();
    if (name == "instances")
        return cmdInstances(args.mid(1));

    const auto found =
        std::find_if(commands.cbegin(), commands.cend(), [&](const Command &c) { return c.name == name; });
    if (found == commands.cend())
        return fail(QStringLiteral("unknown command \"%1\" (see --help)").arg(name));

    Target target;
    QString error;
    if (!resolveTarget(p, &target, &error))
        return fail(error);
    ResilioClient client(target.url, target.username, target.password);
    Ctx ctx{client, p, target, args.mid(1), p.isSet("json"), p.isSet("show-secrets")};
    const int rc = found->run(ctx);
    if (rc != 0)
        explainFailure(client, target);
    return rc;
}
