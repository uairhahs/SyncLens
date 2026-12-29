import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.synclens.app

// Asks for a login once for all waiting requests to the same server.
Dialog {
    id: dialog

    property string key: ""
    property string host: ""
    property var requests: []

    signal cancelled

    function ask(request: var, forKey: string): void {
        requests.push({
            request: request,
            key: forKey
        });
        if (!visible)
            showNext();
    }

    function showNext(): void {
        if (requests.length === 0)
            return;
        key = requests[0].key;
        host = new URL(requests[0].request.url.toString()).host;
        username.text = Backend.savedUsername(key);
        password.clear();
        open();
        (username.text === "" ? username : password).forceActiveFocus();
    }

    // Takes out the waiting requests that `wanted` picks.
    function take(wanted: var): var {
        const taken = requests.filter(wanted);
        requests = requests.filter(entry => !wanted(entry));
        return taken;
    }

    anchors.centerIn: Overlay.overlay
    width: 380
    modal: true
    closePolicy: Popup.CloseOnEscape
    title: qsTr("Sign in to Resilio Sync")

    onAccepted: {
        for (const entry of take(entry => entry.key === key))
            entry.request.dialogAccept(username.text, password.text);
        Backend.rememberLogin(key, username.text, password.text, remember.checked);
        Qt.callLater(showNext);
    }
    onRejected: {
        cancelled();
        for (const entry of take(() => true))
            entry.request.dialogReject();
    }

    footer: DialogButtonBox {
        Button {
            text: qsTr("Sign In")
            DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole
        }

        Button {
            text: qsTr("Cancel")
            DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 12

        Label {
            Layout.fillWidth: true
            elide: Text.ElideRight
            text: qsTr("Connecting to %1").arg(dialog.host)
        }

        TextField {
            id: username

            Layout.fillWidth: true
            placeholderText: qsTr("Username")
            onAccepted: password.forceActiveFocus()
        }

        TextField {
            id: password

            Layout.fillWidth: true
            placeholderText: qsTr("Password")
            echoMode: TextInput.Password
            onAccepted: dialog.accept()
        }

        CheckBox {
            id: remember

            checked: true
            text: qsTr("Remember password")
        }
    }
}
