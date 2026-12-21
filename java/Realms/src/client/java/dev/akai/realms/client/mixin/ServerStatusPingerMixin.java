package dev.akai.realms.client.mixin;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import dev.akai.realms.client.AkaiRealmsClient;
import dev.akai.realms.net.RealmTunnelClient;
import dev.akai.realms.protocol.RealmUri;
import net.minecraft.SharedConstants;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.multiplayer.ServerStatusPinger;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.status.ServerStatus;
import net.minecraft.server.network.EventLoopGroupHolder;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.List;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

@Mixin(ServerStatusPinger.class)
public abstract class ServerStatusPingerMixin {
    @Unique
    private static final Set<String> AKAI_IN_FLIGHT_PINGS = ConcurrentHashMap.newKeySet();

    @Inject(method = "pingServer", at = @At("HEAD"), cancellable = true)
    private void akaiRealms$pingRealmServer(
            ServerData serverData,
            Runnable saveCallback,
            Runnable stateChangedCallback,
            EventLoopGroupHolder eventLoopGroupHolder,
            CallbackInfo ci
    ) {
        if (serverData == null || !RealmUri.isRealmAddress(serverData.ip)) {
            return;
        }
        ci.cancel();

        final String realmUri = serverData.ip;
        serverData.setState(ServerData.State.PINGING);
        serverData.motd = Component.translatable("multiplayer.status.pinging");
        serverData.status = Component.empty();
        serverData.playerList = List.of();
        stateChangedCallback.run();

        if (!AKAI_IN_FLIGHT_PINGS.add(realmUri)) {
            return;
        }

        Thread pingThread = new Thread(() -> {
            try (RealmTunnelClient tunnel = RealmTunnelClient.connect(realmUri)) {
                int localPort = tunnel.localPort();
                long statusStart = System.currentTimeMillis();
                try (Socket sock = new Socket("127.0.0.1", localPort)) {
                    sock.setSoTimeout(5000);
                    DataOutputStream out = new DataOutputStream(sock.getOutputStream());
                    DataInputStream in = new DataInputStream(sock.getInputStream());

                    int clientProto = SharedConstants.getProtocolVersion();
                    ByteArrayOutputStream hsBody = new ByteArrayOutputStream();
                    akaiRealms$writeVarInt(hsBody, 0x00);
                    akaiRealms$writeVarInt(hsBody, clientProto);
                    byte[] hostBytes = "127.0.0.1".getBytes(StandardCharsets.UTF_8);
                    akaiRealms$writeVarInt(hsBody, hostBytes.length);
                    hsBody.write(hostBytes);
                    hsBody.write((localPort >>> 8) & 0xFF);
                    hsBody.write(localPort & 0xFF);
                    akaiRealms$writeVarInt(hsBody, 1);
                    byte[] hsBytes = hsBody.toByteArray();

                    ByteArrayOutputStream req = new ByteArrayOutputStream();
                    akaiRealms$writeVarInt(req, hsBytes.length);
                    req.write(hsBytes);
                    akaiRealms$writeVarInt(req, 1);
                    req.write(0x00);
                    out.write(req.toByteArray());
                    out.flush();

                    akaiRealms$readVarInt(in);
                    int pktId = akaiRealms$readVarInt(in);
                    if (pktId != 0x00) {
                        throw new IllegalStateException("Unexpected status packet id: " + pktId);
                    }
                    int jsonLen = akaiRealms$readVarInt(in);
                    String jsonStr = new String(in.readNBytes(jsonLen), StandardCharsets.UTF_8);
                    long pingMs = Math.max(1L, System.currentTimeMillis() - statusStart);

                    try {
                        long pingStart = System.nanoTime();
                        ByteArrayOutputStream pingPkt = new ByteArrayOutputStream();
                        akaiRealms$writeVarInt(pingPkt, 9);
                        pingPkt.write(0x01);
                        long token = System.currentTimeMillis();
                        for (int i = 7; i >= 0; i--) {
                            pingPkt.write((int) ((token >>> (i * 8)) & 0xFF));
                        }
                        out.write(pingPkt.toByteArray());
                        out.flush();
                        int pongLen = akaiRealms$readVarInt(in);
                        int pongId = akaiRealms$readVarInt(in);
                        if (pongId == 0x01 && pongLen >= 9) {
                            in.readLong();
                            pingMs = Math.max(1L, (System.nanoTime() - pingStart) / 1_000_000L);
                        }
                    } catch (Exception ignored) {
                    }

                    JsonObject root = JsonParser.parseString(jsonStr).getAsJsonObject();
                    String motd = akaiRealms$extractDescription(root.get("description"));
                    int online = 0;
                    int max = 0;
                    if (root.has("players") && root.get("players").isJsonObject()) {
                        JsonObject players = root.getAsJsonObject("players");
                        online = players.has("online") ? players.get("online").getAsInt() : 0;
                        max = players.has("max") ? players.get("max").getAsInt() : 0;
                    }
                    String versionName = "";
                    int protocol = clientProto;
                    if (root.has("version") && root.get("version").isJsonObject()) {
                        JsonObject version = root.getAsJsonObject("version");
                        versionName = version.has("name") ? version.get("name").getAsString() : "";
                        protocol = version.has("protocol") ? version.get("protocol").getAsInt() : clientProto;
                    }
                    if (root.has("favicon") && root.get("favicon").isJsonPrimitive()) {
                        String fav = root.get("favicon").getAsString();
                        String prefix = "data:image/png;base64,";
                        if (fav.startsWith(prefix)) {
                            try {
                                byte[] icon = Base64.getDecoder().decode(fav.substring(prefix.length()).replaceAll("\\s+", ""));
                                serverData.setIconBytes(ServerData.validateIcon(icon));
                            } catch (Exception ignored) {
                            }
                        }
                    }

                    String msColor = pingMs < 100 ? "§a" : (pingMs < 250 ? "§e" : "§c");
                    serverData.motd = Component.literal(motd);
                    serverData.status = Component.empty()
                            .append(Component.literal(msColor + pingMs + "ms "))
                            .append(ServerStatusPinger.formatPlayerCount(online, max));
                    serverData.players = new ServerStatus.Players(max, online, List.of());
                    serverData.version = Component.literal(versionName);
                    serverData.protocol = protocol;
                    serverData.ping = pingMs;
                    serverData.setState(protocol == clientProto ? ServerData.State.SUCCESSFUL : ServerData.State.INCOMPATIBLE);
                    stateChangedCallback.run();
                    saveCallback.run();
                }
            } catch (Exception e) {
                AkaiRealmsClient.LOGGER.warn("[AkaiRealms] status ping failed for {}: {}", realmUri, e.getMessage());
                serverData.motd = Component.literal(e.getMessage() == null ? "Unable to connect" : e.getMessage());
                serverData.status = Component.empty();
                serverData.ping = -1L;
                serverData.setState(ServerData.State.UNREACHABLE);
                stateChangedCallback.run();
            } finally {
                AKAI_IN_FLIGHT_PINGS.remove(realmUri);
            }
        }, "akai-realms-ping");
        pingThread.setDaemon(true);
        pingThread.start();
    }

    @Unique
    private static String akaiRealms$extractDescription(JsonElement elem) {
        if (elem == null || elem.isJsonNull()) {
            return "";
        }
        if (elem.isJsonPrimitive()) {
            return elem.getAsString();
        }
        if (elem.isJsonObject()) {
            JsonObject obj = elem.getAsJsonObject();
            StringBuilder sb = new StringBuilder();
            if (obj.has("text") && obj.get("text").isJsonPrimitive()) {
                sb.append(obj.get("text").getAsString());
            }
            if (obj.has("extra") && obj.get("extra").isJsonArray()) {
                for (JsonElement child : obj.getAsJsonArray("extra")) {
                    sb.append(akaiRealms$extractDescription(child));
                }
            }
            return sb.toString();
        }
        return "";
    }

    @Unique
    private static void akaiRealms$writeVarInt(ByteArrayOutputStream out, int value) {
        while ((value & ~0x7F) != 0) {
            out.write((value & 0x7F) | 0x80);
            value >>>= 7;
        }
        out.write(value);
    }

    @Unique
    private static int akaiRealms$readVarInt(DataInputStream in) throws Exception {
        int numRead = 0;
        int result = 0;
        byte read;
        do {
            read = in.readByte();
            int value = (read & 0x7F);
            result |= (value << (7 * numRead));
            numRead++;
            if (numRead > 5) {
                throw new RuntimeException("VarInt too big");
            }
        } while ((read & 0x80) != 0);
        return result;
    }
}
