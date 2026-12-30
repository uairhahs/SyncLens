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

    // The release whose banner was closed.
    property string dismissed: ""
    property ManageDialog manageDialog: null

    property ListModel model: ListModel {}

    property Instantiator windows: Instantiator {
        model: app.model
        delegate: InstanceWindow {
            fileScript: app.fileScript
            dismissed: app.dismissed
            onDismissRequested: version => app.dismissed = version
            onManageRequested: app.manage(this)
            onInstallRequested: app.confirmInstall()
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

    function confirmInstall(): void {
        const update = JSON.parse(Backend.update);
        const steps = qsTr("SyncLens downloads the new version, then restarts by itself. Your settings are kept.");
        tell({
            title: qsTr("Install Update"),
            text: qsTr("Install SyncLens %1?").arg(update.version),
            note: update.note === "" ? steps : `${steps}\n\n${update.note}`,
            buttons: [qsTr("Install"), qsTr("Cancel")]
        }).clicked.connect(button => {
            if (button === 0)
                Backend.installUpdate();
        });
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
    }
}
