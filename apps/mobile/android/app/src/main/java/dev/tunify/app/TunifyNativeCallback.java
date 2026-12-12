package dev.tunify.app;

public interface TunifyNativeCallback {
    void onAudioDirective(String directiveJson);
    void onPlaybackMetadata(String metadataJson);
    void onBotGuardCommand(String commandJson);
}
