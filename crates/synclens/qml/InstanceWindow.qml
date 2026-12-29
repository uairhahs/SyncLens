import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtWebEngine
import io.synclens.app

ApplicationWindow {
    id: window

    required property string instanceId
    required property string name
    required property string url
    required property string fileScript
    required property string dismissed

    property string health: "unknown"
    property string lastHealth: "unknown"
    // The page crashed too often to reload by itself.
    property bool gaveUp: false
    // Resilio Sync on this machine serves the page, so its paths are ours.
    property bool local: false
    property WebEngineProfile profile: null
    // How many are open in front of this window; DialogWindow counts.
    property int dialogs: 0

    signal manageRequested
    signal installRequested
    signal dismissRequested(version: string)

    function present(): void {
        // show() alone leaves a minimised window in the taskbar.
        if (visibility === Window.Minimized)
            showNormal();
        else
            show();
        raise();
        requestActivate();
    }

    function reconnect(): void {
        Backend.resetCrashes(instanceId);
        gaveUp = false;
        freshPage();
        Backend.probeNow(instanceId);
    }

    // A new view gets a new renderer process.
    function freshPage(): void {
        page.active = false;
        checkLocal();
        page.active = true;
    }

    function checkLocal(): void {
        const now = fileScript !== "" && Backend.isLocal(instanceId);
        if (now === local)
            return;
        local = now;
        applyScripts();
    }

    function applyScripts(): void {
        const scripts = [
            {
                name: "synclens-theme",
                sourceCode: Backend.themeScript,
                injectionPoint: WebEngineScript.DocumentCreation,
                // Shares the page's DOM but not its JavaScript globals.
                worldId: WebEngineScript.ApplicationWorld,
                runsOnSubFrames: false
            }
        ];
        if (local) {
            scripts.push({
                name: "synclens-fs",
                sourceCode: fileScript,
                injectionPoint: WebEngineScript.DocumentCreation,
                // Needs the WebUI's own objects.
                worldId: WebEngineScript.MainWorld,
                runsOnSubFrames: false
            });
        }
        profile.userScripts.collection = scripts;
    }

    title: name === "" || name === "Default" ? "SyncLens" : `SyncLens - ${name}`

    // Hide to the tray; its menu quits.
    onClosing: close => {
        close.accepted = false;
        hide();
    }

    onUrlChanged: {
        // Not while being created.
        if (!profile)
            return;
        lastHealth = "unknown";
        page.active = false;
        requests.stop();
    }

    onXChanged: geometry.restart()
    onYChanged: geometry.restart()
    onWidthChanged: geometry.restart()
    onHeightChanged: geometry.restart()

    Component.onCompleted: {
        [x, y, width, height] = JSON.parse(Backend.windowGeometry(instanceId));
        // In this order: it is kept on disk under its name.
        storedProfile.storageName = instanceId;
        storedProfile.offTheRecord = false;
        storedProfile.persistentCookiesPolicy = WebEngineProfile.ForcePersistentCookies;
        profile = storedProfile;
        applyScripts();
    }

    // The page must go before its profile.
    Component.onDestruction: page.active = false

    // Not a WebEngineProfilePrototype, which needs Qt 6.9.
    WebEngineProfile {
        id: storedProfile
    }

    Timer {
        id: geometry

        interval: 500
        onTriggered: {
            if (window.visibility === Window.Windowed)
                Backend.saveWindow(window.instanceId, window.x, window.y, window.width, window.height);
        }
    }

    // A file manager action, tried until the page has started.
    Timer {
        id: requests

        property string script: ""
        property int tries: 0

        interval: 500
        repeat: true
        onTriggered: {
            if (++tries > 120) {
                stop();
                console.warn("SyncLens: gave up on a file manager request: the WebUI did not start, or Resilio Sync is not running on this computer");
            } else if (page.item) {
                const asked = script;
                page.item.runJavaScript(script, WebEngineScript.MainWorld, done => {
                    if (done === true && asked === requests.script)
                        requests.stop();
                });
            }
        }
    }

    Connections {
        target: Backend

        function onHealthChanged(id: string, health: string): void {
            if (id !== window.instanceId)
                return;
            const previous = window.lastHealth;
            window.lastHealth = health;
            window.health = health;
            if (health !== "running")
                return;
            // After an outage the page still shows the failed load or a dead
            // session, so start afresh.
            if (!page.active || previous !== "unknown")
                window.freshPage();
        }

        function onThemeScriptChanged(): void {
            window.applyScripts();
            if (page.item)
                page.item.runJavaScript(Backend.themeScript, WebEngineScript.ApplicationWorld);
        }

        function onReconnectRequested(id: string): void {
            if (id === window.instanceId)
                window.reconnect();
        }

        function onPageRequest(id: string, script: string): void {
            if (id !== window.instanceId)
                return;
            requests.script = script;
            requests.tries = 0;
            requests.start();
        }
    }

    Component {
        id: settingsComponent

        SettingsDialog {
            onInstallRequested: window.installRequested()
        }
    }

    Component {
        id: aboutComponent

        DialogWindow {
            title: qsTr("About SyncLens")
            buttons: [qsTr("OK")]

            Label {
                Layout.alignment: Qt.AlignHCenter
                font.bold: true
                font.pixelSize: 18
                text: `SyncLens ${Qt.application.version}`
            }

            Label {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: qsTr("An unofficial Qt desktop wrapper for the Resilio Sync WebUI on Linux.")
            }

            MenuSeparator {
                Layout.fillWidth: true
            }

            Label {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                textFormat: Text.StyledText
                opacity: 0.7
                text: qsTr("SyncLens is an independent, community-developed project and is <b>not affiliated with, endorsed by, or sponsored by Resilio, Inc.</b> \"Resilio\" and \"Resilio Sync\" are trademarks of Resilio, Inc. All rights reserved by their respective owners.")
            }
        }
    }

    menuBar: MenuBar {
        enabled: window.dialogs === 0

        Menu {
            title: qsTr("&Menu")

            Action {
                text: qsTr("&Settings...")
                onTriggered: settingsComponent.createObject(null, {
                    transientParent: window,
                    instanceId: window.instanceId
                }).present()
            }

            Action {
                text: qsTr("&Manage Instances...")
                onTriggered: window.manageRequested()
            }

            Action {
                text: qsTr("&Reconnect")
                shortcut: StandardKey.Refresh
                onTriggered: window.reconnect()
            }

            MenuSeparator {}

            Action {
                text: qsTr("&Quit")
                onTriggered: Qt.exit(0)
            }
        }

        Menu {
            title: qsTr("&Help")

            Action {
                text: qsTr("Check for &Updates...")
                onTriggered: {
                    window.dismissRequested("");
                    Backend.checkForUpdates(true);
                }
            }

            Action {
                text: qsTr("&About SyncLens")
                onTriggered: aboutComponent.createObject(null, {
                    transientParent: window
                }).present()
            }
        }
    }

    UpdateBanner {
        id: banner

        dismissed: window.dismissed
        onDismissRequested: version => window.dismissRequested(version)
        onInstallRequested: window.installRequested()
        onDetailsRequested: detailsComponent.createObject(null, {
            transientParent: window
        }).present()
        anchors {
            top: parent.top
            left: parent.left
            right: parent.right
        }
    }

    Component {
        id: detailsComponent

        MessageWindow {
            title: qsTr("Update failed")
            text: Backend.updateStatus
            details: Backend.updateLog
            buttons: [qsTr("Close")]
        }
    }

    Loader {
        id: page

        anchors {
            top: banner.bottom
            left: parent.left
            right: parent.right
            bottom: parent.bottom
        }
        active: false
        visible: window.health === "running" && !window.gaveUp

        sourceComponent: WebPage {
            instanceId: window.instanceId
            url: window.url
            profile: window.profile
            local: window.local
            onLoadStarted: window.checkLocal()
            onCrashed: {
                if (Backend.pageCrashed(window.instanceId))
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
                switch (window.health) {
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
