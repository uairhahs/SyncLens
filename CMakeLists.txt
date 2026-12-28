cmake_minimum_required(VERSION 3.22)
project(SyncLens VERSION 0.3.1 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# Access Qt's data symbols through the GOT instead of copying them into the
# executable. Arch and its derivatives build Qt with no_direct_extern_access:
# its libraries carry GNU_PROPERTY_1_NEEDED_INDIRECT_EXTERN_ACCESS, and the
# loader refuses (exit 127) an executable with copy relocations against their
# protected symbols, such as QSocketNotifier::staticMetaObject. Such a Qt adds
# the flag to its consumers itself; a Qt built without it (Debian's, which the
# per-user tarball is built against) does not, so add it here so the tarball
# also runs on Arch's Qt. GCC and Clang spell the flag differently.
include(CheckCXXCompilerFlag)
if(CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
    set(SYNCLENS_INDIRECT_EXTERN_FLAG -mno-direct-extern-access)
elseif(CMAKE_CXX_COMPILER_ID MATCHES "Clang")
    set(SYNCLENS_INDIRECT_EXTERN_FLAG -fno-direct-access-external-data)
endif()
if(SYNCLENS_INDIRECT_EXTERN_FLAG)
    check_cxx_compiler_flag(${SYNCLENS_INDIRECT_EXTERN_FLAG} HAVE_INDIRECT_EXTERN_ACCESS)
    if(HAVE_INDIRECT_EXTERN_ACCESS)
        add_compile_options(${SYNCLENS_INDIRECT_EXTERN_FLAG})
    endif()
endif()

set(CMAKE_AUTOMOC ON)
set(CMAKE_AUTORCC ON)
set(CMAKE_AUTOUIC ON)

find_package(Qt6 6.8 REQUIRED COMPONENTS
    Core
    Gui
    Widgets
    WebEngineWidgets
    WebChannel
    Network
    DBus
    Svg
)

qt_add_executable(synclens
    src/main.cpp

    src/app/Application.h
    src/app/Application.cpp
    src/app/MainWindow.h
    src/app/MainWindow.cpp
    src/app/SyncInstance.h
    src/app/SyncInstance.cpp
    src/app/SingleInstance.h
    src/app/SingleInstance.cpp
    src/app/QuitOnSignal.h
    src/app/QuitOnSignal.cpp
    src/app/UpdateChecker.h
    src/app/UpdateChecker.cpp
    src/app/UpdateInstaller.h
    src/app/UpdateInstaller.cpp

    src/webview/WebViewHost.h
    src/webview/WebViewHost.cpp

    src/fs/FileBridge.h
    src/fs/FileBridge.cpp
    src/fs/LocalResilio.h
    src/fs/LocalResilio.cpp

    src/health/HealthMonitor.h
    src/health/HealthMonitor.cpp

    src/theme/ThemeManager.h
    src/theme/ThemeManager.cpp

    src/tray/TrayController.h
    src/tray/TrayController.cpp

    src/settings/SettingsManager.h
    src/settings/SettingsManager.cpp
    src/settings/CredentialStore.h
    src/settings/CredentialStore.cpp

    src/ui/AboutDialog.h
    src/ui/AboutDialog.cpp
    src/ui/SettingsDialog.h
    src/ui/SettingsDialog.cpp
    src/ui/InstanceManagerDialog.h
    src/ui/InstanceManagerDialog.cpp

    resources/resources.qrc
)

target_link_libraries(synclens PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::WebEngineWidgets
    Qt6::WebChannel
    Qt6::Network
    Qt6::DBus
    Qt6::Svg
)

# synclensctl: command-line client for the WebUI API. Core and Network only,
# so it runs on a headless host.
qt_add_executable(synclensctl
    src/cli/main.cpp
    src/cli/Cli.h
    src/cli/Output.cpp
    src/cli/Target.cpp
    src/cli/Api.cpp
    src/cli/CmdFolders.cpp
    src/cli/CmdDevice.cpp
    src/cli/CmdJobs.cpp
    src/api/ResilioClient.h
    src/api/ResilioClient.cpp
    src/settings/SettingsManager.h
    src/settings/SettingsManager.cpp
    src/settings/CredentialStore.h
    src/settings/CredentialStore.cpp
)
target_link_libraries(synclensctl PRIVATE Qt6::Core Qt6::Network)
target_include_directories(synclensctl PRIVATE src)
target_compile_definitions(synclensctl PRIVATE SYNCLENS_VERSION="${PROJECT_VERSION}")

# Optional: libsecret for secure credential persistence via the
# freedesktop Secrets Service (GNOME Keyring / KWallet).
find_package(PkgConfig QUIET)
if(PkgConfig_FOUND)
    pkg_check_modules(LIBSECRET QUIET libsecret-1)
    if(LIBSECRET_FOUND)
        message(STATUS "libsecret found: credential persistence enabled")
        target_compile_definitions(synclens PRIVATE HAS_LIBSECRET)
        target_include_directories(synclens PRIVATE ${LIBSECRET_INCLUDE_DIRS})
        target_link_libraries(synclens PRIVATE ${LIBSECRET_LIBRARIES})
        target_compile_definitions(synclensctl PRIVATE HAS_LIBSECRET)
        target_include_directories(synclensctl PRIVATE ${LIBSECRET_INCLUDE_DIRS})
        target_link_libraries(synclensctl PRIVATE ${LIBSECRET_LIBRARIES})
    else()
        message(STATUS "libsecret not found: credentials not persisted across sessions (install libsecret-1-dev / libsecret to enable)")
    endif()
endif()

target_include_directories(synclens PRIVATE src)
target_compile_definitions(synclens PRIVATE SYNCLENS_VERSION="${PROJECT_VERSION}")

install(TARGETS synclens synclensctl DESTINATION bin)
install(FILES resources/synclens.desktop DESTINATION share/applications)
# File manager actions: share, show and add a folder from Dolphin and Nemo.
install(FILES resources/fm/synclens-servicemenu.desktop
    DESTINATION share/kio/servicemenus RENAME synclens.desktop)
# Double-clicking a .rsls placeholder syncs the item to this device.
install(FILES resources/fm/synclens-mime.xml
    DESTINATION share/mime/packages RENAME synclens.xml)
install(FILES resources/fm/synclens-placeholder.desktop DESTINATION share/applications)
install(FILES
    resources/fm/synclens-share.nemo_action
    resources/fm/synclens-show.nemo_action
    resources/fm/synclens-add.nemo_action
    resources/fm/synclens-sync.nemo_action
    resources/fm/synclens-remove-local.nemo_action
    resources/fm/synclens-remove-all.nemo_action
    DESTINATION share/nemo/actions)
install(FILES resources/icons/synclens.svg DESTINATION share/icons/hicolor/scalable/apps)
# Tray icons use KDE's current-color-scheme stylesheet so the panel recolours them.
install(FILES
    resources/icons/synclens-tray-healthy.svg
    resources/icons/synclens-tray-connecting.svg
    resources/icons/synclens-tray-stopped.svg
    resources/icons/synclens-tray-error.svg
    DESTINATION share/icons/hicolor/scalable/status)
# systemd user service, installed to the per-user unit directory so users
# can opt in with: systemctl --user enable synclens.service
include(GNUInstallDirs)
set(SYNCLENS_BINDIR "${CMAKE_INSTALL_FULL_BINDIR}")
configure_file(resources/synclens.service.in synclens.service @ONLY)
install(FILES ${CMAKE_CURRENT_BINARY_DIR}/synclens.service DESTINATION lib/systemd/user)
