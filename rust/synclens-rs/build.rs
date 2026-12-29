use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("io.synclens.app").qml_files([
        "qml/LoginDialog.qml",
        "qml/Main.qml",
        "qml/WebPage.qml",
    ]))
    .qt_module("Quick")
    .qt_module("WebEngineQuick")
    .files(["src/backend.rs", "src/icon.rs", "src/webengine.rs"])
    .qrc("icons.qrc")
    .build();
}
