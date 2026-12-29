import QtQuick
import QtWebEngine
import io.synclens.app

// The WebUI: one renderer process, its links and its sign-in.
WebEngineView {
    id: view

    signal crashed

    // Per page load, by login key: the requests waiting for a saved login, or
    // null once that login has been tried.
    property var logins: ({})
    property bool loginCancelled: false

    function follow(action: string, url: url): void {
        if (action === "open")
            Qt.openUrlExternally(url);
    }

    url: Backend.url

    onLoadingChanged: info => {
        if (info.status === WebEngineView.LoadStartedStatus) {
            logins = {};
            loginCancelled = false;
        }
    }

    onRenderProcessTerminated: status => {
        if (status !== WebEngineView.NormalTerminationStatus)
            crashed();
    }

    onNavigationRequested: request => {
        const clicked = request.navigationType === WebEngineNavigationRequest.LinkClickedNavigation;
        const action = Backend.linkAction(request.url.toString(), request.isMainFrame, clicked);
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
        const key = Backend.loginKey(request.url.toString());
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

    Connections {
        target: Backend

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
