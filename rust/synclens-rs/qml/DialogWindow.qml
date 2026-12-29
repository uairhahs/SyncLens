import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// A dialog with a window of its own, so it also works while the app is hidden
// in the tray. Deleted once closed.
ApplicationWindow {
    id: dialog

    default property alias content: column.data
    // The first is the default.
    property var buttons: [qsTr("OK"), qsTr("Cancel")]
    // Leaves it open after a button, until dismiss().
    property bool stayOpen: false
    property bool closable: true
    property int contentWidth: 440
    readonly property int fullHeight: body.implicitHeight + 40

    signal clicked(button: int)

    function present(): void {
        show();
        raise();
        requestActivate();
    }

    function count(change: int): void {
        if (transientParent?.dialogs !== undefined)
            transientParent.dialogs += change;
    }

    function dismiss(): void {
        closable = true;
        close();
    }

    function press(button: int): void {
        clicked(button);
        if (!stayOpen)
            dismiss();
    }

    flags: Qt.Dialog
    modality: Qt.ApplicationModal
    width: contentWidth + 40
    height: fullHeight
    minimumWidth: contentWidth + 40
    minimumHeight: fullHeight
    maximumHeight: fullHeight

    // Resizing by the window manager replaces the binding above.
    onFullHeightChanged: height = fullHeight

    onClosing: close => {
        close.accepted = closable;
        if (closable) {
            count(-1);
            destroy(200);
        }
    }

    Component.onCompleted: count(1)

    Shortcut {
        sequence: "Escape"
        onActivated: dialog.close()
    }

    ColumnLayout {
        id: body

        focus: true
        spacing: 20
        anchors {
            fill: parent
            margins: 20
        }

        // Qt offers a dialog's shortcuts to the window behind it as well, so
        // take the ones of its menu bar, which would open there.
        Keys.onShortcutOverride: event => {
            event.accepted = event.key === Qt.Key_F5 || (event.modifiers === Qt.AltModifier && (event.key === Qt.Key_M || event.key === Qt.Key_H));
        }

        // From a text field; a focused button takes the key itself.
        Keys.onReturnPressed: dialog.press(0)
        Keys.onEnterPressed: dialog.press(0)

        ColumnLayout {
            id: column

            Layout.fillWidth: true
            spacing: 10
        }

        RowLayout {
            Layout.alignment: Qt.AlignRight
            visible: dialog.buttons.length > 0

            Repeater {
                model: dialog.buttons

                Button {
                    required property int index
                    required property string modelData

                    text: modelData
                    highlighted: index === 0
                    focus: index === 0
                    onClicked: dialog.press(index)
                    Keys.onReturnPressed: dialog.press(index)
                    Keys.onEnterPressed: dialog.press(index)
                }
            }
        }
    }
}
