package dev.akai.realms.client.mixin;

import dev.akai.realms.client.AkaiRealmsClient;
import dev.akai.realms.client.ConnectingRealmScreen;
import dev.akai.realms.net.RealmTunnelClient;
import dev.akai.realms.protocol.RealmUri;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.ConnectScreen;
import net.minecraft.client.gui.screens.DisconnectedScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.multiplayer.TransferState;
import net.minecraft.client.multiplayer.resolver.ServerAddress;
import net.minecraft.network.chat.Component;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import java.util.concurrent.atomic.AtomicBoolean;

@Mixin(ConnectScreen.class)
public abstract class ConnectScreenMixin {
    @Inject(method = "startConnecting", at = @At("HEAD"), cancellable = true)
    private static void akaiRealms$interceptRealmConnect(
            Screen parent,
            Minecraft minecraft,
            ServerAddress address,
            ServerData serverData,
            boolean quickPlay,
            TransferState transferState,
            CallbackInfo ci
    ) {
        String candidate = null;
        if (serverData != null && RealmUri.isRealmAddress(serverData.ip)) {
            candidate = serverData.ip;
        } else if (address != null && RealmUri.isRealmAddress(address.getHost())) {
            candidate = address.getHost();
        }
        if (candidate == null) {
            return;
        }

        final String realmAddress = candidate;
        final AtomicBoolean cancelled = new AtomicBoolean(false);
        ci.cancel();

        ConnectingRealmScreen connectingScreen = new ConnectingRealmScreen(
                parent,
                cancelled,
                Component.translatable("akai_realms.status.connecting")
        );
        minecraft.setScreenAndShow(connectingScreen);

        Thread connectThread = new Thread(() -> {
            try {
                AkaiRealmsClient.LOGGER.info("[AkaiRealms] connecting via {}", realmAddress);
                RealmTunnelClient tunnel = RealmTunnelClient.connect(
                        realmAddress,
                        key -> minecraft.execute(() -> connectingScreen.updateStatus(Component.translatable(key)))
                );
                if (cancelled.get()) {
                    tunnel.close();
                    return;
                }
                AkaiRealmsClient.setActiveTunnel(tunnel);
                int localPort = tunnel.localPort();
                ServerData proxied = new ServerData(
                        serverData != null ? serverData.name : "Akai Realm",
                        "127.0.0.1:" + localPort,
                        ServerData.Type.OTHER
                );
                if (serverData != null && serverData.getIconBytes() != null) {
                    proxied.setIconBytes(serverData.getIconBytes());
                }
                minecraft.execute(() -> {
                    if (!cancelled.get()) {
                        ConnectScreen.startConnecting(
                                parent,
                                minecraft,
                                new ServerAddress("127.0.0.1", localPort),
                                proxied,
                                quickPlay,
                                transferState
                        );
                    }
                });
            } catch (Exception e) {
                if (cancelled.get()) {
                    return;
                }
                AkaiRealmsClient.LOGGER.error("[AkaiRealms] realm connect failed", e);
                minecraft.execute(() -> minecraft.setScreenAndShow(new DisconnectedScreen(
                        parent,
                        Component.translatable("connect.failed"),
                        Component.literal(e.getMessage() == null ? e.toString() : e.getMessage())
                )));
            }
        }, "akai-realms-connect");
        connectThread.setDaemon(true);
        connectThread.start();
    }
}
