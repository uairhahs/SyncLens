use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("io.synclens.app").qml_files([
        "qml/DialogWindow.qml",
        "qml/InstanceDialog.qml",
        "qml/InstanceWindow.qml",
        "qml/LoginDialog.qml",
        "qml/Main.qml",
        "qml/ManageDialog.qml",
        "qml/MessageWindow.qml",
        "qml/SettingsDialog.qml",
        "qml/UpdateBanner.qml",
        "qml/UrlWarning.qml",
        "qml/WebPage.qml",
    ]))
    .qt_module("Quick")
    .qt_module("WebEngineQuick")
    .files(["src/backend.rs", "src/qt.rs"])
    .qrc("icons.qrc")
    .build();
}
