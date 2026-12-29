import QtQuick
import QtQuick.Dialogs
import QtWebChannel
import QtWebEngine
import io.synclens.app

// The WebUI: one renderer process, its links and its sign-in.
WebEngineView {
    id: view

    required property string instanceId
    // Whether the page may reach the file manager.
    property bool local: false

    signal crashed
    signal loadStarted

    // Per page load, by login key: the requests waiting for a saved login, or
    // null once that login has been tried.
    property var logins: ({})
    property bool loginCancelled: false

    function follow(action: string, url: url): void {
        if (action === "open")
            Qt.openUrlExternally(url);
    }

    webChannel: local ? channel : null

    onLoadingChanged: info => {
        if (info.status === WebEngineView.LoadStartedStatus) {
            logins = {};
            loginCancelled = false;
            loadStarted();
        }
    }

    onRenderProcessTerminated: status => {
        if (status !== WebEngineView.NormalTerminationStatus)
            crashed();
    }

    onNavigationRequested: request => {
        const clicked = request.navigationType === WebEngineNavigationRequest.LinkClickedNavigation;
        const action = Backend.linkAction(instanceId, request.url.toString(), request.isMainFrame, clicked);
        if (action === "load")
            return;
        request.reject();
        follow(action, request.url);
    }

    onNewWindowRequested: request => {
        const url = request.requestedUrl.toString();
        // window.open() may give the address only later; a hidden page waits.
        if (url === "" || url.startsWith("about:"))
            request.openIn(popup.createObject(view));
        else
            follow(Backend.newWindowAction(url), request.requestedUrl);
    }

    onAuthenticationDialogRequested: request => {
        request.accepted = true;
        if (loginCancelled) {
            request.dialogReject();
            return;
        }
        // Each origin has its own key, so a saved password only ever goes to
        // the server it was saved for.
        const key = Backend.loginKey(instanceId, request.url.toString());
        if (logins[key] === undefined) {
            logins[key] = [request];
            Backend.loadLogin(key);
        } else if (logins[key] !== null) {
            logins[key].push(request);
        } else {
            // The saved login was refused.
            dialog.ask(request, key);
        }
    }

    WebChannel {
        id: channel

        registeredObjects: [bridge]
    }

    // What resources/fs/fs-bridge.js calls. Each call checks again that the
    // page is the instance's own and that Resilio Sync here still serves it.
    QtObject {
        id: bridge

        signal pathsChosen(requestId: int, paths: var)

        function allowed(): bool {
            return view.local && Backend.mayUseFiles(view.instanceId, view.url.toString());
        }

        function openPath(path: string): bool {
            return allowed() && Backend.openPath(path);
        }

        function choosePaths(requestId: int, folders: bool, multiple: bool, startDir: string): void {
            if (!allowed()) {
                pathsChosen(requestId, []);
                return;
            }
            const component = folders ? folderDialog : fileDialog;
            fallback[requestId] = () => component.createObject(view, {
                    requestId: requestId,
                    multiple: multiple,
                    currentFolder: Backend.fileUrl(startDir)
                }).open();
            Backend.choosePaths(view.instanceId, requestId, folders, multiple, startDir);
        }

        function notify(title: string, message: string): void {
            Backend.notify(view.instanceId, title, message);
        }

        WebChannel.id: "synclensFs"
    }

    // By request: opens Qt's own dialog, for a desktop without one.
    property var fallback: ({})

    Component {
        id: folderDialog

        FolderDialog {
            property int requestId
            property bool multiple

            title: qsTr("Choose a Folder")
            onAccepted: {
                bridge.pathsChosen(requestId, JSON.parse(Backend.localPaths(selectedFolder.toString())));
                destroy();
            }
            onRejected: {
                bridge.pathsChosen(requestId, []);
                destroy();
            }
        }
    }

    Component {
        id: fileDialog

        FileDialog {
            property int requestId
            property bool multiple

            title: qsTr("Choose Files")
            fileMode: multiple ? FileDialog.OpenFiles : FileDialog.OpenFile
            onAccepted: {
                bridge.pathsChosen(requestId, JSON.parse(Backend.localPaths(selectedFiles.join("\n"))));
                destroy();
            }
            onRejected: {
                bridge.pathsChosen(requestId, []);
                destroy();
            }
        }
    }

    Connections {
        target: Backend

        function onPathsChosen(id: string, requestId: int, paths: string): void {
            if (id !== view.instanceId || !view.fallback[requestId])
                return;
            const openFallback = view.fallback[requestId];
            delete view.fallback[requestId];
            if (paths === "")
                openFallback();
            else
                bridge.pathsChosen(requestId, JSON.parse(paths));
        }

        function onLoginLoaded(key: string, found: bool, username: string, password: string) {
            const waiting = view.logins[key];
            if (!waiting)
                return;
            view.logins[key] = null;
            for (const request of waiting) {
                if (found)
                    request.dialogAccept(username, password);
                else
                    dialog.ask(request, key);
            }
        }
    }

    LoginDialog {
        id: dialog

        onCancelled: view.loginCancelled = true
    }

    Component {
        id: popup

        WebEngineView {
            id: hidden

            visible: false
            profile: view.profile
            onNavigationRequested: request => {
                const url = request.url.toString();
                if (!request.isMainFrame || url === "" || url.startsWith("about:"))
                    return;
                request.reject();
                view.follow(Backend.newWindowAction(url), request.url);
                hidden.destroy();
            }

            // One that never navigates is not kept.
            Timer {
                interval: 60000
                running: true
                onTriggered: hidden.destroy()
            }
        }
    }
}
