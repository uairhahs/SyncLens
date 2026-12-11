// SyncLens: file manager hooks for a Resilio Sync instance on this machine.
//
// The WebUI has a desktop mode, used by Resilio's own apps, in which it asks
// the host app to open folders and files (btasync.openpath). In the browser
// mode SyncLens runs it in, those entry points are left out. This script
// supplies btasync.openpath, so Resilio's own code calls it where that code
// is still present, and adds the few entry points browser mode drops. The
// WebUI itself, its API traffic and its folder browser are left as they are.
//
// SyncLens injects this only when a Resilio process on this machine serves
// the page, and the native side checks that again on every call.
//
// What it relies on in the WebUI. If an update changes one of these, the
// feature that uses it stops appearing; nothing else is affected.
//   window.Backbone.View.prototype.setElement  (to find a row's model)
//   app.onAppReady, app.folders, app.files, app.appInfo.placeholders_enabled
//   folder and file models: get("path"), get("archive"), get("synclevel"),
//     get("disconnectedByOwner"), canOpen()
//   transfer rows: <tr> views with a.nameLabel and Resilio's .shareButton
//   add menu: #add-folder-btn-group .folder-type[data-choice="0"]
//   selective sync: window.requestAction("action=setfilemode&..."), the call
//     Resilio's own file browser makes; folder get("folderid"),
//     get("ismanaged"), get("access"), get("secrettype"); getfileslist items
//     (name, type, selectedfordownload, progress); folder
//     get("queue_download_files"), get("queue_download_size"),
//     get("down_eta"), get("onlinepeerscount"); and the browser-mode
//     row method openTransferLocation(), which opens that file browser
//   file links in warning dialogs: .modal a[data-path]
//   folder menu: #folder-context, Resilio's own .openarchive-trigger handler
//   folder picker: #add-folder-dialog, #add-directory, .addFolder,
//     view.okClicked(), view.isMultiSelect(), view.paths,
//     view.options.onlyFolders
//   window.btalert, $.t("fileUnavailableTitle"), $.t("fileIsNotAvailableAt"),
//     $.t("optionsMenu.openArchive")
(function () {
  "use strict";
  if (window.__synclensFs) return;
  window.__synclensFs = true;

  var native = null; // the "synclensFs" object from FileBridge
  var pending = {}; // choosePaths request id -> callback
  var nextRequest = 1;
  var SYNCLEVEL_SELECTIVE = 1; // SYNC_SYNCLEVEL_CONNECTED in the WebUI
  var FT_FOLDER = 2; // SyncConstants.FT_FOLDER: a folder in getfileslist

  // ---- Find the WebUI view (and so its model) behind a DOM element --------
  function patchBackbone(bb) {
    try {
      var proto = bb.View.prototype;
      if (proto.__synclensPatched) return;
      var setElement = proto.setElement;
      proto.setElement = function () {
        var result = setElement.apply(this, arguments);
        if (this.el) this.el.__synclensView = this;
        return result;
      };
      proto.__synclensPatched = true;
    } catch (e) {}
  }

  if (window.Backbone) {
    patchBackbone(window.Backbone);
  } else {
    // The WebUI assigns window.Backbone while it loads; patch it then, before
    // any view exists.
    var backbone;
    Object.defineProperty(window, "Backbone", {
      configurable: true,
      enumerable: true,
      get: function () {
        return backbone;
      },
      set: function (value) {
        backbone = value;
        if (value && value.View) patchBackbone(value);
      },
    });
  }

  function viewFor(el, test) {
    for (; el && el !== document; el = el.parentNode) {
      var view = el.__synclensView;
      if (view && test(view)) return view;
    }
    return null;
  }

  function inCollection(collection, model) {
    return !!(
      model &&
      collection &&
      collection.get &&
      collection.get(model.id) === model
    );
  }

  function transferRowView(el) {
    return viewFor(el, function (v) {
      return (
        v.el.tagName === "TR" &&
        (inCollection(app.folders, v.model) || inCollection(app.files, v.model))
      );
    });
  }

  // ---- Native calls -------------------------------------------------------
  var lastOpen = { path: null, at: 0 };

  // Resolves to true when the path exists here and was opened.
  function openPath(path) {
    return new Promise(function (resolve) {
      if (!native || !path) return resolve(false);
      // A double click also delivers two clicks: open once.
      var now = Date.now();
      if (lastOpen.path === path && now - lastOpen.at < 1000)
        return resolve(true);
      lastOpen = { path: path, at: now };
      native.openPath(path, function (ok) {
        resolve(!!ok);
      });
    });
  }

  function choosePaths(folders, multiple, startDir, callback) {
    var id = nextRequest++;
    pending[id] = callback;
    native.choosePaths(id, folders, multiple, startDir || "");
  }

  // ---- The WebUI's own desktop hooks --------------------------------------
  // Resilio's code calls btasync.openpath (for example "Open archive"), and
  // its router asks btasync.getParameter for a route passed in at start.
  // Defined only once the WebUI has started, because while starting it reads
  // window.btasync to choose its storage and translation code, and those
  // must stay in browser mode.
  function installBtasync() {
    if (window.btasync) return;
    window.btasync = {
      openpath: function (args) {
        return openPath(args && args.path);
      },
      getParameter: function () {
        return Promise.resolve("");
      },
    };
  }

  // ---- Entry points browser mode leaves out --------------------------------
  // Selective sync folders whose files are chosen in Resilio's file browser
  // (browser mode opens it on click). On Linux, items not downloaded are
  // NAME.rsls placeholder files; the browser shows them all in one place.
  function webOpensSelectiveSync(model) {
    return (
      inCollection(app.folders, model) &&
      model.get("synclevel") === SYNCLEVEL_SELECTIVE &&
      !(app.appInfo && app.appInfo.placeholders_enabled) &&
      !model.get("disconnectedByOwner")
    );
  }

  function openTransfer(event, view) {
    var model = view.model;
    // As in Resilio's desktop apps, every folder opens in the file manager;
    // the selective sync file browser moves to the folder menu.
    if (!model.canOpen || !model.canOpen()) return;
    event.preventDefault();
    event.stopPropagation();
    openPath(model.get("path"));
  }

  function fileUnavailable(link, path) {
    try {
      window.btalert({
        title: $.t("fileUnavailableTitle"),
        message: $.t("fileIsNotAvailableAt", {
          filename: link.textContent,
          path: path,
        }),
      });
    } catch (e) {}
  }

  function openFileLink(event, link) {
    var path = link.getAttribute("data-path");
    if (!path) return;
    event.preventDefault();
    event.stopPropagation();
    try {
      $(link).tooltip("hide");
    } catch (e) {}
    if (path.charAt(0) !== "/") {
      var owner = viewFor(link, function (v) {
        return v.model && v.model.get && v.model.get("path");
      });
      if (owner)
        path = owner.model.get("path").replace(/\/+$/, "") + "/" + path;
    }
    openPath(path).then(function (ok) {
      if (!ok) fileUnavailable(link, path);
    });
  }

  function onClick(event) {
    var target = event.target;
    if (!native || !window.app || !target || !target.closest) return;

    var menuItem = target.closest(
      "a.synclens-open-folder, a.synclens-choose-files",
    );
    if (menuItem) {
      var menu = viewFor(menuItem, function (v) {
        return !!v.model;
      });
      event.preventDefault();
      event.stopPropagation();
      if (menu) {
        try {
          menu.hide();
        } catch (e) {}
        if (menuItem.classList.contains("synclens-choose-files")) {
          // Resilio's own browser-mode click handler: its file browser.
          var row = rowFor(menu.model);
          if (row) row.__synclensView.openTransferLocation();
        } else {
          openPath(menu.model.get("path"));
        }
      }
      return;
    }

    var name = target.closest("a.nameLabel");
    if (name) {
      var row = transferRowView(name);
      if (row) openTransfer(event, row);
      return;
    }

    var fileLink = target.closest(".modal a[data-path]");
    if (fileLink) openFileLink(event, fileLink);
  }

  function onDoubleClick(event) {
    var target = event.target;
    if (!native || !window.app || !target || !target.closest) return;
    if (target.closest("a.nameLabel, button, input, .menuButton")) return;
    var row = transferRowView(target);
    if (row) openTransfer(event, row);
  }

  function menuItem(className, iconClass, label) {
    var li = document.createElement("li");
    li.className = "has-icon";
    var a = document.createElement("a");
    a.className = className;
    a.href = "javascript:void(0);";
    var icon = document.createElement("span");
    icon.className = "mycon " + iconClass;
    a.appendChild(icon);
    a.appendChild(document.createTextNode(label));
    li.appendChild(a);
    return li;
  }

  // Folder menu: "Open in file manager", and Resilio's own "Open archive"
  // item, which browser mode leaves out of the template. The archive item
  // carries Resilio's class, so Resilio's handler runs it.
  function extendFolderMenu() {
    var el = document.getElementById("folder-context");
    if (!el || el.querySelector(".synclens-open-folder")) return;
    var view = el.__synclensView;
    var model = view && view.model;
    var list = el.querySelector("ul") || el;
    if (!model || !inCollection(app.folders, model) || !model.canOpen()) return;
    var first = list.querySelector("li");
    // The folder's own icon from its row, at menu size.
    var row = rowFor(model);
    var rowIcon = row && row.querySelector(".mycon[class*='mycon-folder']");
    var openItem = menuItem(
      "synclens-open-folder",
      rowIcon ? rowIcon.className.replace(/^\s*mycon\s*/, "") : "",
      "Open in file manager",
    );
    var openIcon = openItem.querySelector(".mycon");
    openIcon.style.width = openIcon.style.height = "16px";
    openIcon.style.backgroundSize = "16px 16px";
    list.insertBefore(openItem, first);
    if (webOpensSelectiveSync(model)) {
      list.insertBefore(
        menuItem("synclens-choose-files", "", "Choose files to sync\u2026"),
        first,
      );
    }
    if (model.get("archive") && !el.querySelector(".openarchive-trigger")) {
      list.insertBefore(
        menuItem(
          "openarchive-trigger",
          "mycon-menu-openarchive",
          $.t("optionsMenu.openArchive"),
        ),
        first,
      );
    }
  }

  // Folder picker (adding a folder, storage paths, license file, files to
  // share): a "Browse..." button for the system dialog, next to Resilio's
  // own browser. The choice goes through the picker's own OK handler.
  function extendFolderPicker() {
    var el = document.getElementById("add-folder-dialog");
    if (!el || el.querySelector(".synclens-browse")) return;
    var view = el.__synclensView;
    var newFolder = el.querySelector(".addFolder");
    var input = el.querySelector("#add-directory");
    if (!view || !newFolder || !input || !view.okClicked) return;

    var button = document.createElement("button");
    button.type = "button";
    button.className =
      newFolder.className
        .replace(/\baddFolder\b/, "")
        .replace(/\bdisabled\b/, "") + " synclens-browse";
    button.textContent = "Browse…";
    button.title = "Choose with the system file dialog";
    button.style.marginLeft = "6px";
    newFolder.parentNode.insertBefore(button, newFolder.nextSibling);

    button.addEventListener("click", function (event) {
      event.preventDefault();
      event.stopPropagation();
      var folders = !(view.options && view.options.onlyFolders === false);
      var multiple = !!(view.isMultiSelect && view.isMultiSelect());
      choosePaths(
        folders,
        multiple,
        input.value || input.placeholder,
        function (paths) {
          if (!paths || !paths.length) return;
          if (multiple) view.paths = paths;
          else input.value = paths[0];
          view.okClicked();
        },
      );
    });
  }

  // ---- Requests from the file manager (synclens --share/--show/--add) ------
  // SyncLens calls window.__synclensRequest(action, path, id) until it
  // returns true. Each one goes through Resilio's own UI: its share dialog,
  // its folder list and its Add Folder dialog.
  var handledRequests = {};

  function folderForPath(path) {
    var best = null;
    var bestLength = -1;
    app.folders.each(function (model) {
      var root = (model.get("path") || "").replace(/\/+$/, "");
      if (!root) return;
      var inside = path === root || path.indexOf(root + "/") === 0;
      if (inside && root.length > bestLength) {
        best = model;
        bestLength = root.length;
      }
    });
    return best;
  }

  function rowFor(model) {
    var rows = document.querySelectorAll("tr");
    for (var i = 0; i < rows.length; i++) {
      var view = rows[i].__synclensView;
      if (view && view.model === model) return rows[i];
    }
    return null;
  }

  function showFolder(model) {
    var row = rowFor(model);
    if (!row) return;
    row.scrollIntoView({ block: "center" });
    var outline = row.style.outline;
    row.style.outline = "2px solid currentColor";
    setTimeout(function () {
      row.style.outline = outline;
    }, 2500);
  }

  function shareFolder(model) {
    showFolder(model);
    var row = rowFor(model);
    var button = row && row.querySelector(".shareButton");
    if (button) button.click(); // Resilio's own share dialog
  }

  function addFolder(path) {
    var standard = document.querySelector(
      '#add-folder-btn-group .folder-type[data-choice="0"]',
    );
    if (!standard) return;
    standard.click(); // Resilio's own Add Folder dialog
    var tries = 0;
    (function fill() {
      var dialog = document.getElementById("add-folder-dialog");
      var input = dialog && dialog.querySelector("#add-directory");
      // The dialog clears the field as it opens: fill it in afterwards.
      if (input && dialog.classList.contains("in")) {
        setTimeout(function () {
          input.value = path;
          input.focus();
        }, 150);
        return;
      }
      if (++tries < 50) setTimeout(fill, 100);
    })();
  }

  // Folder permission as Resilio computes it (Folder.getFolderType):
  // 3 read & write, 4 owner. Only those may remove files from all devices.
  function canRemoveFromAll(folder) {
    if (folder.get("ismanaged")) {
      var access = folder.get("access");
      return access === 3 || access === 4;
    }
    return folder.get("secrettype") === 1; // read & write key
  }

  // Sync, "Remove from this device" and "Remove from all devices": the
  // setfilemode call Resilio's selective sync file browser makes.
  function setFileMode(action, folder, path) {
    var root = folder.get("path").replace(/\/+$/, "");
    // An item not on this device is a placeholder, NAME.rsls (for folders
    // too); Resilio's file list and setfilemode use NAME.
    var relative = path.slice(root.length + 1).replace(/\.rsls$/, "");
    // From the file manager: answer with a desktop notification, not a
    // dialog in a window the user is not looking at.
    var fail = function (message) {
      tell(folder.get("name"), message);
    };
    if (folder.get("synclevel") !== SYNCLEVEL_SELECTIVE) {
      return fail(
        "Selective sync is off for " +
          folder.get("name") +
          ", so everything in it is already on this device.",
      );
    }
    if (!relative) {
      return fail(
        "Choose a file or folder inside " +
          folder.get("name") +
          ", or use Choose files to sync in its menu.",
      );
    }
    if (action === "remove-all" && !canRemoveFromAll(folder)) {
      return fail(
        "Your access to " +
          folder.get("name") +
          " does not allow removing files from other devices.",
      );
    }
    var query =
      "action=setfilemode&" +
      $.param({
        folderid: folder.get("folderid"),
        path: relative,
        selected: action === "sync",
        removefromall: action === "remove-all",
      });
    // Warnings reach SyncLens's log (journalctl --user), unlike console.log.
    var log = function (outcome) {
      console.warn(
        "SyncLens: " +
          action +
          " " +
          relative +
          " in " +
          folder.get("name") +
          ": " +
          outcome,
      );
    };
    var send = function (name) {
      window.requestAction(query).then(function (reply) {
        onReply(reply, name);
      }, onError);
    };
    var onReply = function (reply, name) {
      // Replies are {status, value}; anything but 200 is a refusal.
      log(JSON.stringify(reply));
      if (!reply || reply.status !== 200) {
        var value = (reply && reply.value) || {};
        var detail = value.message || value.error || (reply && reply.status);
        return fail(
          "Resilio Sync could not do this" +
            (detail ? " (" + detail + ")." : "."),
        );
      }
      tell(folder.get("name"), doneMessage(action, name, folder));
    };
    var onError = function (xhr) {
      log("request failed: " + (xhr && xhr.status));
      fail("Resilio Sync could not do this.");
    };

    // Resilio accepts setfilemode for a path it does not track (one in the
    // folder's IgnoreList, say) and does nothing. Its file browser only
    // offers these actions on items in its file list, and "Remove from this
    // device" only on ones that are here (selectiveSyncShowRemoveFromThis-
    // Option): check the same, with the getfileslist call the browser makes.
    var slash = relative.lastIndexOf("/");
    var parent = slash < 0 ? "" : relative.slice(0, slash);
    var name = relative.slice(slash + 1);
    window
      .requestAction(
        "action=getfileslist&" +
          $.param({ folderid: folder.get("folderid"), path: parent }),
      )
      .then(function (reply) {
        var files = (reply && reply.value && reply.value.files) || [];
        var item = null;
        for (var i = 0; i < files.length; i++)
          if (files[i].name === name) item = files[i];
        if (!item) {
          log("not in Resilio's file list");
          return fail(
            "Resilio Sync does not sync \u201c" +
              name +
              "\u201d. It may be in the folder's IgnoreList.",
          );
        }
        var here =
          item.selectedfordownload &&
          (item.type === FT_FOLDER || parseFloat(item.progress) === 1);
        if (action === "sync" && here) {
          log("already on this device");
          return fail("\u201c" + name + "\u201d is already on this device.");
        }
        if (action === "remove-local" && !here) {
          log("not on this device");
          return fail(
            "\u201c" +
              name +
              "\u201d is not on this device" +
              (item.selectedfordownload
                ? " yet: it is still downloading."
                : "."),
          );
        }
        send(name);
      }, onError);
  }

  function tell(title, message) {
    if (native) native.notify(title, message);
    else window.btalert({ title: title, message: message });
  }

  function formatSize(bytes) {
    var units = ["bytes", "KB", "MB", "GB", "TB"];
    var i = 0;
    for (; bytes >= 1000 && i < units.length - 1; i++) bytes /= 1000;
    return (i ? bytes.toFixed(bytes < 10 ? 1 : 0) : bytes) + " " + units[i];
  }

  function formatDuration(seconds) {
    var hours = Math.floor(seconds / 3600);
    var minutes = Math.round((seconds % 3600) / 60);
    if (!hours) return Math.max(minutes, 1) + " min";
    return hours + " h " + minutes + " min";
  }

  // What happens next, so a download queued behind others does not look
  // like a request that did nothing.
  function doneMessage(action, name, folder) {
    var quoted = "\u201c" + name + "\u201d";
    if (action === "remove-all")
      return quoted + " will be removed from all devices.";
    if (action === "remove-local")
      return (
        quoted +
        " will be removed from this device. Other devices keep it; " +
        "double-click its .rsls placeholder to get it back."
      );
    var message = quoted + " will download to this device.";
    var waiting = folder.get("queue_download_files") || 0;
    if (folder.get("onlinepeerscount") === 0) {
      message +=
        " No device that has " +
        folder.get("name") +
        " is online, so it will download when one is.";
    } else if (waiting > 1) {
      message +=
        " " +
        waiting.toLocaleString() +
        " files (" +
        formatSize(folder.get("queue_download_size") || 0) +
        ") are waiting to download in " +
        folder.get("name") +
        ", and Resilio Sync downloads them in its own order";
      var eta = folder.get("down_eta");
      message += eta > 0 ? ": about " + formatDuration(eta) + " to go." : ".";
    }
    return message;
  }

  function handleRequest(action, path, id) {
    if (handledRequests[id]) return true;
    handledRequests[id] = true;
    var folder = folderForPath(path);
    if (folder && /^(sync|remove-local|remove-all)$/.test(action)) {
      setFileMode(action, folder, path);
    } else if (/^(sync|remove-local|remove-all)$/.test(action)) {
      tell("Not synced", path + " is not in a folder Resilio Sync syncs.");
    } else if (action === "add") {
      if (folder) showFolder(folder);
      else addFolder(path);
    } else if (!folder) {
      window.btalert({
        title: "Not synced",
        message:
          path +
          " is not in a folder Resilio Sync syncs. " +
          'Use "Add to Resilio Sync" to add it.',
      });
    } else if (action === "share") {
      shareFolder(folder);
    } else {
      showFolder(folder);
    }
    return true;
  }

  function start() {
    document.addEventListener("click", onClick, true);
    document.addEventListener("dblclick", onDoubleClick, true);
    new MutationObserver(function () {
      try {
        extendFolderMenu();
      } catch (e) {}
      try {
        extendFolderPicker();
      } catch (e) {}
    }).observe(document.documentElement, { childList: true, subtree: true });
    installBtasync();
    window.__synclensRequest = function (action, path, id) {
      try {
        return handleRequest(action, path, id);
      } catch (e) {
        return true; // a request that fails once would fail on every retry
      }
    };
  }

  // ---- Connect to SyncLens, then wait for the WebUI to start ---------------
  function whenAppReady(callback) {
    var tries = 0;
    (function poll() {
      if (window.app && typeof app.onAppReady === "function")
        return app.onAppReady(callback);
      if (++tries < 600) setTimeout(poll, 200); // up to two minutes
    })();
  }

  function connect() {
    if (typeof qt === "undefined" || !qt.webChannelTransport) return;
    new QWebChannel(qt.webChannelTransport, function (channel) {
      native = channel.objects.synclensFs;
      if (!native) return;
      native.pathsChosen.connect(function (id, paths) {
        var callback = pending[id];
        delete pending[id];
        if (callback) callback(paths);
      });
      whenAppReady(start);
    });
  }

  if (document.readyState === "loading")
    document.addEventListener("DOMContentLoaded", connect);
  else connect();
})();
