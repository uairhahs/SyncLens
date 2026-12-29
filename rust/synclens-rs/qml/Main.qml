import QtQml
import QtQml.Models
import QtQuick
import io.synclens.app

// One window per instance, shown one at a time, and the app's own messages.
QtObject {
    id: app

    // The page's half of the file manager integration. Qt's channel script
    // shares its function scope, so it does not become a page global.
    readonly property string fileScript: {
        const request = new XMLHttpRequest();
        request.open("GET", "qrc:/qtwebchannel/qwebchannel.js", false);
        request.send();
        if (request.responseText === "") {
            console.warn("SyncLens: file manager integration unavailable: no qwebchannel.js");
            return "";
        }
        return `(function () {\n${request.responseText}\n${Backend.fileScript}\n})();`;
    }

    property MessageWindow progress: null
    property ManageDialog manageDialog: null

    property ListModel model: ListModel {}

    property Instantiator windows: Instantiator {
        model: app.model
        delegate: InstanceWindow {
            fileScript: app.fileScript
            onManageRequested: app.manage(this)
        }
    }

    property Component messageComponent: Component {
        MessageWindow {}
    }

    property Component manageComponent: Component {
        ManageDialog {}
    }

    function windowFor(id: string): var {
        for (let i = 0; i < windows.count; ++i) {
            const window = windows.objectAt(i);
            if (window.instanceId === id)
                return window;
        }
        return null;
    }

    function visibleWindow(): var {
        for (let i = 0; i < windows.count; ++i) {
            if (windows.objectAt(i).visible)
                return windows.objectAt(i);
        }
        return null;
    }

    // Changed in place, so the other windows keep their pages.
    function syncModel(): void {
        const wanted = JSON.parse(Backend.instances);
        for (let i = model.count - 1; i >= 0; --i) {
            if (!wanted.some(entry => entry.instanceId === model.get(i).instanceId))
                model.remove(i);
        }
        for (const entry of wanted) {
            let at = 0;
            while (at < model.count && model.get(at).instanceId !== entry.instanceId)
                ++at;
            if (at < model.count)
                model.set(at, entry);
            else
                model.append(entry);
        }
    }

    function switchTo(id: string): void {
        const target = windowFor(id);
        if (!target)
            return;
        for (let i = 0; i < windows.count; ++i) {
            if (windows.objectAt(i) !== target)
                windows.objectAt(i).hide();
        }
        target.present();
    }

    function tell(properties: var): MessageWindow {
        properties.transientParent = visibleWindow();
        const window = messageComponent.createObject(null, properties);
        window.present();
        return window;
    }

    function manage(caller: InstanceWindow): void {
        if (manageDialog) {
            manageDialog.present();
            return;
        }
        manageDialog = manageComponent.createObject(null, {
            transientParent: caller,
            currentId: caller.instanceId
        });
        manageDialog.done.connect(id => app.switchTo(id));
        manageDialog.present();
    }

    Component.onCompleted: {
        syncModel();
        Backend.start();
    }

    property Connections backend: Connections {
        target: Backend

        function onInstancesChanged(): void {
            app.syncModel();
        }

        function onShowRequested(id: string): void {
            app.switchTo(id);
        }

        function onQuitRequested(): void {
            // Not quit(): that closes the windows first, and they only hide.
            Qt.exit(0);
        }

        function onOpenUrlRequested(url: string): void {
            Qt.openUrlExternally(url);
        }

        function onMessage(title: string, text: string): void {
            app.tell({
                title: title,
                text: text
            });
        }

        function onRemoveEverywhereRequested(path: string): void {
            const name = path.replace(/\/+$/, "").split("/").pop();
            app.tell({
                title: qsTr("Remove from All Devices"),
                text: qsTr("Remove \u201c%1\u201d from all devices?").arg(name),
                note: qsTr("Resilio Sync will delete %1 on every device that syncs this folder.").arg(path),
                buttons: [qsTr("Cancel"), qsTr("Remove from All Devices")]
            }).clicked.connect(button => {
                if (button === 1)
                    Backend.removeEverywhere(path);
            });
        }

        function onUpdateAvailable(version: string, url: string, canInstall: bool, note: string): void {
            const buttons = [qsTr("Release Notes"), qsTr("Close")];
            if (canInstall)
                buttons.unshift(qsTr("Update Now"));
            app.tell({
                title: qsTr("Update available"),
                text: qsTr("SyncLens %1 is available (you have %2).").arg(version).arg(Qt.application.version),
                note: note,
                buttons: buttons
            }).clicked.connect(button => {
                if (buttons[button] === qsTr("Release Notes")) {
                    Qt.openUrlExternally(url);
                } else if (canInstall && button === 0) {
                    app.progress = app.tell({
                        title: qsTr("Updating SyncLens"),
                        text: qsTr("Updating SyncLens to %1...").arg(version),
                        busy: true,
                        buttons: []
                    });
                    Backend.installUpdate();
                }
            });
        }

        function onUpdateProgress(line: string): void {
            if (app.progress)
                app.progress.note = line;
        }

        function onUpdateFinished(version: string, error: string): void {
            if (app.progress)
                app.progress.dismiss();
            app.progress = null;
            if (error !== "") {
                app.tell({
                    title: qsTr("Update failed"),
                    text: qsTr("SyncLens %1 was not installed.").arg(version),
                    note: error.split("\n")[0],
                    details: error.includes("\n") ? error : "",
                    buttons: [qsTr("Close")]
                });
                return;
            }
            app.tell({
                title: qsTr("Update installed"),
                text: qsTr("SyncLens %1 is installed. Restart SyncLens to use it.").arg(version),
                buttons: [qsTr("Restart Now"), qsTr("Later")]
            }).clicked.connect(button => {
                if (button === 0)
                    Backend.restart();
            });
        }
    }
}
