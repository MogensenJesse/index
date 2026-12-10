// Bridge viewer helper: lets the cache viewer (viewer.py) ask Bridge to build previews for a folder.
// Install: copy this file to Bridge's Startup Scripts folder, restart Bridge, and allow the script when asked.
#target bridge

if (BridgeTalk.appName == "bridge") {
    (function () {
        // Must match JOBS in viewer.py.
        var jobs = new Folder(Folder.temp.fsName + "/bridge-viewer-jobs");
        if (!jobs.exists) jobs.create();

        function writeError(text) {
            var f = new File(jobs.fsName + "/last-error.log");
            f.encoding = "UTF-8";
            f.open("w");
            f.write(text);
            f.close();
        }

        // The viewer drops a .txt file holding a folder path. Opening that folder makes Bridge build its
        // thumbnails and previews in its own background threads; the viewer reads them from Bridge's cache.
        // Runs as a timer, never as a modal loop, so Bridge stays usable while it waits.
        $.global.bridgeViewerPoll = function () {
            try {
                var files = jobs.getFiles("*.txt");
                if (!files.length) return;
                files.sort(function (a, b) { return a.modified - b.modified; });
                var job = files[files.length - 1]; // only the newest request matters
                job.encoding = "UTF-8";
                job.open("r");
                var path = job.read();
                job.close();
                for (var i = 0; i < files.length; i++) files[i].remove();
                var folder = new Folder(path);
                if (!folder.exists) { writeError("Folder not found: " + path); return; }
                // ponytail: this moves Bridge's front window; use a dedicated window if that gets in the way.
                app.document.thumbnail = new Thumbnail(folder);
            } catch (e) {
                writeError(e.toString() + " (line " + e.line + ")"); // an alert here would repeat every second
            }
        };

        app.scheduleTask("bridgeViewerPoll()", 1000, true);
    })();
}
