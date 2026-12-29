import QtQuick
import QtQuick.Window
import QtWebEngine

Window {
    visible: true
    width: 1024
    height: 768
    title: "SyncLens"

    WebEngineView {
        anchors.fill: parent
        url: "http://127.0.0.1:8888/gui/"
    }
}
