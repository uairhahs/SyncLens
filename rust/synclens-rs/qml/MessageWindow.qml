import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

DialogWindow {
    id: message

    property alias text: heading.text
    property string note: ""
    property string details: ""
    property bool busy: false

    buttons: [qsTr("OK")]
    closable: !busy

    Label {
        id: heading

        Layout.fillWidth: true
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        font.bold: message.note !== ""
    }

    // Selectable, since it may hold a command to copy.
    TextEdit {
        Layout.fillWidth: true
        visible: message.note !== ""
        readOnly: true
        selectByMouse: true
        wrapMode: Text.Wrap
        textFormat: TextEdit.PlainText
        color: palette.windowText
        selectionColor: palette.highlight
        selectedTextColor: palette.highlightedText
        text: message.note
    }

    ScrollView {
        Layout.fillWidth: true
        Layout.preferredHeight: 200
        visible: message.details !== ""

        TextArea {
            readOnly: true
            font.family: "monospace"
            text: message.details
        }
    }

    ProgressBar {
        Layout.fillWidth: true
        visible: message.busy
        indeterminate: true
    }
}
