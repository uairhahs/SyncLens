import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.synclens.app

// The name and address of one instance.
DialogWindow {
    id: dialog

    property alias name: name.text
    property alias url: url.text
    readonly property bool valid: Backend.isValidUrl(url.text.trim())

    signal accepted(name: string, url: string)

    title: qsTr("Instance Settings")
    stayOpen: true

    onClicked: button => {
        if (button === 0 && !valid) {
            warning.visible = true;
            return;
        }
        if (button === 0)
            accepted(name.text.trim(), url.text.trim());
        dismiss();
    }

    Component.onCompleted: {
        name.selectAll();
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
}
