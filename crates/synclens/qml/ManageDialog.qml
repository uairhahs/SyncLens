import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import io.synclens.app

DialogWindow {
    id: dialog

    property string currentId: ""
    property string defaultId: Backend.defaultInstance()
    readonly property var selected: list.currentIndex >= 0 ? entries.get(list.currentIndex) : null

    // The instance to show.
    signal done(id: string)

    function edit(index: int): void {
        const entry = entries.get(index);
        prompt(entry.name, entry.url, (name, url) => entries.set(index, {
                name: name,
                url: url
            }));
    }

    function add(): void {
        prompt(qsTr("New Instance"), "http://127.0.0.1:8888/gui/", (name, url) => {
            entries.append({
                instanceId: Backend.newId(),
                name: name,
                url: url
            });
            list.currentIndex = entries.count - 1;
        });
    }

    function remove(index: int): void {
        const wasDefault = entries.get(index).instanceId === defaultId;
        entries.remove(index);
        if (wasDefault)
            defaultId = entries.get(0).instanceId;
        list.currentIndex = Math.min(index, entries.count - 1);
    }

    function prompt(name: string, url: string, accepted: var): void {
        const window = instanceComponent.createObject(null, {
            transientParent: dialog,
            name: name,
            url: url
        });
        window.accepted.connect(accepted);
        window.present();
    }

    title: qsTr("Manage Sync Instances")
    contentWidth: 520

    onClicked: button => {
        if (button !== 0)
            return;
        const instances = [];
        for (let i = 0; i < entries.count; ++i) {
            const entry = entries.get(i);
            instances.push({
                instanceId: entry.instanceId,
                name: entry.name,
                url: entry.url
            });
        }
        const show = selected ? selected.instanceId : "";
        Backend.saveInstances(JSON.stringify(instances), defaultId);
        if (show !== "")
            done(show);
    }

    Component.onCompleted: {
        for (const entry of JSON.parse(Backend.instances)) {
            entries.append(entry);
            if (entry.instanceId === currentId)
                list.currentIndex = entries.count - 1;
        }
        list.forceActiveFocus();
    }

    Component {
        id: instanceComponent

        InstanceDialog {}
    }

    ListModel {
        id: entries
    }

    Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: qsTr("Each instance connects to a separate Resilio Sync WebUI and maintains its own browser session. The default instance opens when you click the tray icon.")
    }

    Frame {
        Layout.fillWidth: true
        Layout.preferredHeight: 180
        padding: 1

        ListView {
            id: list

            anchors.fill: parent
            clip: true
            keyNavigationEnabled: true
            currentIndex: -1
            model: entries

            ScrollBar.vertical: ScrollBar {}

            delegate: ItemDelegate {
                required property int index
                required property string instanceId
                required property string name
                required property string url

                width: ListView.view.width
                highlighted: ListView.isCurrentItem
                text: `${name}  -  ${url}` + (instanceId === dialog.defaultId ? "  " + qsTr("(default)") : "")
                onClicked: list.currentIndex = index
                onDoubleClicked: dialog.edit(index)
            }
        }
    }

    RowLayout {
        Button {
            text: qsTr("&Add")
            onClicked: dialog.add()
        }

        Button {
            text: qsTr("&Edit")
            enabled: dialog.selected !== null
            onClicked: dialog.edit(list.currentIndex)
        }

        Button {
            text: qsTr("&Remove")
            enabled: dialog.selected !== null && entries.count > 1
            onClicked: dialog.remove(list.currentIndex)
        }

        Button {
            text: qsTr("&Set as Default")
            enabled: dialog.selected !== null && dialog.selected.instanceId !== dialog.defaultId
            onClicked: dialog.defaultId = dialog.selected.instanceId
        }
    }
}
