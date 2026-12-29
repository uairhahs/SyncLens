import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Stays hidden until the user tried to save an address that is not one.
Label {
    property bool shown: true

    Layout.fillWidth: true
    visible: false
    opacity: shown ? 1 : 0
    wrapMode: Text.Wrap
    color: "#d9534f"
    text: qsTr("Please enter a valid http:// or https:// URL.\nExample: http://127.0.0.1:8888/gui/")
}
