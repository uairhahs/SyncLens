import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.synclens.app

// One instance's name and address, and the settings all share.
DialogWindow {
    id: dialog

    required property string instanceId
    signal installRequested

    readonly property bool valid: Backend.isValidUrl(url.text.trim())

    title: qsTr("SyncLens Settings")
    stayOpen: true

    onClicked: button => {
        if (button === 0 && !valid) {
            warning.visible = true;
            return;
        }
        if (button === 0) {
            Backend.saveSettings(instanceId, JSON.stringify({
                name: name.text.trim(),
                url: url.text.trim(),
                startMinimized: startMinimized.checked,
                launchOnLogin: launchOnLogin.checked,
                notifications: notifications.checked,
                checkForUpdates: checkForUpdates.checked,
                theme: theme.currentValue
            }));
        }
        dismiss();
    }

    Component.onCompleted: {
        const settings = JSON.parse(Backend.settings(instanceId));
        name.text = settings.values.name;
        url.text = settings.values.url;
        startMinimized.checked = settings.values.startMinimized;
        launchOnLogin.checked = settings.values.launchOnLogin;
        notifications.checked = settings.values.notifications;
        checkForUpdates.checked = settings.values.checkForUpdates;
        theme.model = settings.themes;
        theme.currentIndex = Math.max(0, settings.themes.findIndex(entry => entry.id === settings.values.theme));
        name.forceActiveFocus();
    }

    GridLayout {
        Layout.fillWidth: true
        columns: 2

        Label {
            text: qsTr("Name:")
        }

        TextField {
            id: name

            Layout.fillWidth: true
        }

        Label {
            text: qsTr("WebUI URL:")
        }

        TextField {
            id: url

            Layout.fillWidth: true
        }
    }

    UrlWarning {
        id: warning

        shown: !dialog.valid
    }

    MenuSeparator {
        Layout.fillWidth: true
    }

    CheckBox {
        id: startMinimized

        text: qsTr("Start minimized to tray")
    }

    CheckBox {
        id: launchOnLogin

        text: qsTr("Launch on login (XDG autostart)")
    }

    CheckBox {
        id: notifications

        text: qsTr("Enable desktop notifications")
    }

    RowLayout {
        Label {
            text: qsTr("WebUI theme:")
        }

        ComboBox {
            id: theme

            Layout.fillWidth: true
            textRole: "label"
            valueRole: "id"
            ToolTip.visible: hovered && !popup.visible
            ToolTip.delay: 700
            ToolTip.text: qsTr("Recolours the WebUI. A theme also picks light or dark, overriding Resilio's Appearance setting.")
        }

        Button {
            text: qsTr("&Open Themes Folder")
            onClicked: Backend.openThemesFolder()
            ToolTip.visible: hovered
            ToolTip.delay: 700
            ToolTip.text: qsTr("Add your own themes here as .json files. user.css in the folder above is applied on top.")
        }
    }

    MenuSeparator {
        Layout.fillWidth: true
    }

    Label {
        font.bold: true
        text: qsTr("Updates")
    }

    CheckBox {
        id: checkForUpdates

        text: qsTr("Check for updates at start and daily")
    }

    RowLayout {
        Button {
            readonly property var update: Backend.update === "" ? null : JSON.parse(Backend.update)
            readonly property bool installs: update !== null && update.canInstall

            enabled: !Backend.installing
            text: installs ? qsTr("&Install %1").arg(update.version) : qsTr("&Check for Updates")
            onClicked: {
                if (installs)
                    dialog.installRequested();
                else
                    Backend.checkForUpdates(false);
            }
        }

        Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            maximumLineCount: 3
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: Backend.updateStatus !== "" ? Backend.updateStatus : qsTr("Installed: %1").arg(Qt.application.version)
        }
    }
}
