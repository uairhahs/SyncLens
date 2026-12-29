import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtWebEngine
import io.synclens.app

ApplicationWindow {
    id: window

    property string lastHealth: "unknown"
    // The page crashed too often to reload by itself.
    property bool gaveUp: false
    property WebEngineProfile profile: null

    function reconnect() {
        Backend.resetCrashes();
        gaveUp = false;
        freshPage();
        Backend.probeNow();
    }

    // A new view gets a new renderer process.
    function freshPage() {
        page.active = false;
        page.active = true;
    }

    width: 1024
    height: 768
    visible: true
    title: Backend.title

    // Hide to the tray; its menu quits.
    onClosing: close => {
        close.accepted = false;
        hide();
    }

    Component.onCompleted: {
        profile = prototype.instance();
        profile.userScripts.collection = [
            {
                name: "synclens-theme",
                sourceCode: Backend.themeScript,
                injectionPoint: WebEngineScript.DocumentCreation,
                // Shares the page's DOM but not its JavaScript globals.
                worldId: WebEngineScript.ApplicationWorld,
                runsOnSubFrames: false
            }
        ];
        Backend.start();
    }

    WebEngineProfilePrototype {
        id: prototype

        storageName: Backend.instanceId
        persistentCookiesPolicy: WebEngineProfile.ForcePersistentCookies
    }

    Connections {
        target: Backend

        function onHealthChanged() {
            const previous = window.lastHealth;
            window.lastHealth = Backend.health;
            if (Backend.health !== "running")
                return;
            // After an outage the page still shows the failed load or a dead
            // session, so start afresh.
            if (!page.active)
                page.active = true;
            else if (previous !== "unknown")
                window.freshPage();
        }

        function onOpenRequested() {
            // show() alone leaves a minimised window in the taskbar.
            if (window.visibility === Window.Minimized)
                window.showNormal();
            else
                window.show();
            window.raise();
            window.requestActivate();
        }

        function onReconnectRequested() {
            window.reconnect();
        }

        function onQuitRequested() {
            // Not quit(): that closes the windows first, and onClosing refuses.
            Qt.exit(0);
        }
    }

    Shortcut {
        sequences: [StandardKey.Refresh]
        onActivated: window.reconnect()
    }

    Loader {
        id: page

        anchors.fill: parent
        active: false
        visible: Backend.health === "running" && !window.gaveUp

        sourceComponent: WebPage {
            profile: window.profile
            onCrashed: {
                if (Backend.pageCrashed())
                    Qt.callLater(window.freshPage);
                else
                    window.gaveUp = true;
            }
        }
    }

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 480)
        spacing: 12
        visible: !page.visible

        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            text: {
                if (window.gaveUp)
                    return qsTr("The page keeps crashing, so SyncLens stopped reloading it.");
                switch (Backend.health) {
                case "stopped":
                    return qsTr("The Resilio Sync daemon does not appear to be running.\nStart the service and SyncLens will reconnect automatically.");
                case "unreachable":
                    return qsTr("The Resilio Sync WebUI is not responding.\nCheck that the daemon is running and the URL is correct.");
                default:
                    return qsTr("Connecting to Resilio Sync...");
                }
            }
        }

        Button {
            Layout.alignment: Qt.AlignHCenter
            text: qsTr("Reconnect")
            onClicked: window.reconnect()
        }
    }
}
