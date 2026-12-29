use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(QmlModule::new("io.synclens.app").qml_file("qml/Main.qml"))
        .qt_module("Quick")
        .qt_module("WebEngineQuick")
        .file("src/webengine.rs")
        .build();
}
