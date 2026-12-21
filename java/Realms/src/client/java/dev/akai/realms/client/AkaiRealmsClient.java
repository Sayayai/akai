package dev.akai.realms.client;

import dev.akai.realms.net.RealmTunnelClient;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import java.util.concurrent.atomic.AtomicReference;

public final class AkaiRealmsClient implements ClientModInitializer {
    public static final String MOD_ID = "akai_realms";
    public static final Logger LOGGER = LoggerFactory.getLogger(MOD_ID);
    private static final AtomicReference<RealmTunnelClient> ACTIVE_TUNNEL = new AtomicReference<>();

    @Override
    public void onInitializeClient() {
        ClientPlayConnectionEvents.DISCONNECT.register((handler, client) -> closeActiveTunnel());
        LOGGER.info("[AkaiRealms] initialized client mod");
    }

    public static void setActiveTunnel(RealmTunnelClient tunnel) {
        RealmTunnelClient prev = ACTIVE_TUNNEL.getAndSet(tunnel);
        if (prev != null && prev != tunnel) {
            prev.close();
        }
    }

    public static void closeActiveTunnel() {
        RealmTunnelClient prev = ACTIVE_TUNNEL.getAndSet(null);
        if (prev != null) {
            prev.close();
            LOGGER.info("[AkaiRealms] closed active realm tunnel");
        }
    }
}
