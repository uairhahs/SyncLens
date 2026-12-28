#pragma once

// Shared pieces of synclensctl: output, the target instance, API calls and
// the command table. Each Cmd*.cpp file adds the commands for one area.

#include "api/ResilioClient.h"

#include <QCommandLineParser>
#include <QJsonArray>
#include <QJsonObject>
#include <QJsonValue>
#include <QList>
#include <QPair>
#include <QString>
#include <QStringList>
#include <QTextStream>

#include <functional>

namespace cli
{

QTextStream &out();
QTextStream &err();

// Prints "synclensctl: MESSAGE" to stderr and returns 1.
int fail(const QString &message);

// ---- output (Output.cpp) ------------------------------------------------------

void printTable(const QList<QStringList> &rows);
void printJson(const QJsonValue &value);
QString humanSize(double bytes);
// Epoch seconds as "2026-11-30 14:05 (1d ago)"; 0 or missing is "never".
QString when(qint64 epoch);
// A JSON value as one table cell: strings as they are, objects compact.
QString cell(const QJsonValue &value);
// Replaces secret fields (keys, passwords) with "<hidden>", at any depth.
// Returns how many it hid.
int redact(QJsonValue *value);
// Prints a reply value: an object as KEY VALUE rows, an array of objects as
// a table, anything else as is. --json prints the JSON instead.
void printValue(const QJsonValue &value, bool json);
// Reads "on/off/true/false/yes/no/1/0".
bool parseBool(const QString &text, bool *ok);

// ---- the target instance (Target.cpp) -----------------------------------------

struct Target
{
    QString url;
    QString username;
    QString password;
    // The saved instance this is, if any (also when --url names its URL).
    QString instanceId;
    QString instanceName;
    // Where the password came from: "saved", "SYNCLENS_PASSWORD",
    // "--password-file", or empty when there is none.
    QString loginSource;
};

bool resolveTarget(const QCommandLineParser &p, Target *t, QString *error);
// After a failed call, says which instance and URL it went to and, for a
// refused connection or login, what is likely wrong and how to fix it.
void explainFailure(const ResilioClient &client, const Target &t);
// instances [set-url INSTANCE URL]
int cmdInstances(const QStringList &args);
// Saves a new password for an instance URL (after `password`).
void saveLogin(const Target &t, const QString &username, const QString &password);

// ---- calls (Api.cpp) --------------------------------------------------------

using Params = QList<QPair<QString, QString>>;

struct Ctx
{
    ResilioClient &client;
    const QCommandLineParser &p;
    const Target &target;
    QStringList args; // positional arguments after the command
    bool json = false;
    bool showSecrets = false;

    bool has(const QString &option) const { return p.isSet(option); }
    QString opt(const QString &option) const { return p.value(option); }
};

// Calls an action. Fails (prints, returns false) on a transport error and on
// an error the reply reports itself. *value gets the reply's "value", or the
// whole reply without "status" when it has none.
bool call(Ctx &c, const QString &action, const Params &params = {}, QJsonValue *value = nullptr,
          QJsonObject *reply = nullptr);
// Calls an action and prints its value (redacted unless --show-secrets).
int callAndPrint(Ctx &c, const QString &action, const Params &params = {});
// Prints a value, redacted unless --show-secrets, with a note when hidden.
void show(Ctx &c, QJsonValue value);

// Asks "PROMPT [y/N]" on stderr unless --yes; true for yes.
bool confirm(const Ctx &c, const QString &prompt);

// ---- the action catalogue (Api.cpp) -------------------------------------------

enum class Kind
{
    Read,      // only reads
    Write,     // changes this device, reversibly
    Dangerous, // deletes, unlinks, changes logins or reaches other devices
    Internal,  // the WebUI's own bookkeeping; not useful from a CLI
};

struct ActionParam
{
    const char *name;
    bool required;
    const char *help;
};

struct Action
{
    const char *name;
    const char *group;
    Kind kind;
    const char *command; // the synclensctl command that covers it, or ""
    const char *summary;
    QList<ActionParam> params;
};

const QList<Action> &catalogue();
const Action *findAction(const QString &name);

// ---- folders (CmdFolders.cpp) ------------------------------------------------

bool fetchFolders(Ctx &c, QJsonArray *folders);
// Finds one folder by id, path or name (case-insensitive).
bool findFolder(Ctx &c, const QString &key, QJsonObject *folder);
QString folderId(const QJsonObject &folder);

// ---- the command table (main.cpp and Cmd*.cpp) --------------------------------

struct Command
{
    QString name;
    QString group;
    QString usage;   // arguments, e.g. "FOLDER [KEY=VALUE...]"
    QString summary; // one line
    std::function<int(Ctx &)> run;
};

QList<Command> folderCommands();
QList<Command> deviceCommands();
QList<Command> jobCommands();
QList<Command> apiCommands();

} // namespace cli
