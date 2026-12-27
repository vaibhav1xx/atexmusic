// @name Skip short songs
// @description Goes on to the next song when one is shorter than you like.
// @icon SkipForward
// @category Playback
// @permission none
// @version 1.0
// @author AteX Music

AteX.settings.define([
    { id: "seconds", type: "number", label: "Shortest song, in seconds", min: 10, max: 180, step: 10, default: 60 },
]);

AteX.Player.addEventListener("songchange", () => {
    const song = AteX.Player.data?.item;
    const length = AteX.Player.getDuration();
    if (!song || !length || length >= AteX.settings.get("seconds") * 1000) return;
    AteX.Player.next();
    AteX.showNotification(`Skipped ${song.name}`);
});
