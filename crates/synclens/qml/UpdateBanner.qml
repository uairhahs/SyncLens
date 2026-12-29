import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.synclens.app

// Across the top of the window while there is a newer release: offers it,
// follows the install, and says so if that failed.
Rectangle {
    id: banner

    required property string dismissed
    readonly property var update: Backend.update === "" ? null : JSON.parse(Backend.update)
    readonly property bool failed: Backend.updateLog !== ""

    signal dismissRequested(version: string)
    signal detailsRequested
    signal installRequested

    visible: update !== null && (Backend.installing || dismissed !== update.version)
    height: visible ? row.implicitHeight + 16 : 0
    color: palette.alternateBase

    RowLayout {
        id: row

        spacing: 8
        anchors {
            left: parent.left
            right: parent.right
            verticalCenter: parent.verticalCenter
            leftMargin: 12
            rightMargin: 8
        }

        BusyIndicator {
            Layout.preferredWidth: 24
            Layout.preferredHeight: 24
            visible: Backend.installing
            running: visible
        }

        Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            maximumLineCount: 3
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: {
                if (!banner.update)
                    return "";
                if (Backend.installing)
                    return qsTr("Updating to %1. SyncLens restarts when it is ready. %2").arg(banner.update.version).arg(Backend.updateStatus);
                if (banner.failed)
                    return Backend.updateStatus;
                if (banner.update.canInstall)
                    return qsTr("SyncLens %1 is ready to install.").arg(banner.update.version);
                return qsTr("SyncLens %1 is available. %2").arg(banner.update.version).arg(banner.update.note);
            }
        }

        Button {
            visible: banner.failed && !Backend.installing
            text: qsTr("Details")
            onClicked: banner.detailsRequested()
        }

        Button {
            visible: !Backend.installing
            text: qsTr("Release Notes")
            onClicked: Qt.openUrlExternally(banner.update.url)
        }

        Button {
            visible: banner.update !== null && banner.update.canInstall && !Backend.installing
            highlighted: true
            text: banner.failed ? qsTr("Try Again") : qsTr("Install")
            onClicked: banner.installRequested()
        }

        ToolButton {
            visible: !Backend.installing
            text: "\u2715"
            Accessible.name: qsTr("Close")
            onClicked: banner.dismissRequested(banner.update.version)
        }
    }

    Rectangle {
        width: parent.width
        height: 1
        anchors.bottom: parent.bottom
        color: palette.mid
    }
}
