package dev.akai.realms.protocol;

import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public final class RealmRendezvousClient {
    private static final HttpClient HTTP = HttpClient.newBuilder()
            .connectTimeout(Duration.ofSeconds(10))
            .build();

    private static final Pattern ADDRESSES_ARRAY = Pattern.compile("\"addresses\"\\s*:\\s*\\[(.*?)]", Pattern.DOTALL);
    private static final Pattern QUOTED_STRING = Pattern.compile("\"([^\"]+)\"");

    private RealmRendezvousClient() {
    }

    public static List<String> connect(RealmUri uri, String room, List<String> localAddrs, String nonceHex, String obfsHex) throws Exception {
        StringBuilder addrsJson = new StringBuilder("[");
        for (int i = 0; i < localAddrs.size(); i++) {
            if (i > 0) {
                addrsJson.append(',');
            }
            addrsJson.append('"').append(escapeJson(localAddrs.get(i))).append('"');
        }
        addrsJson.append(']');

        String body = "{\"addresses\":" + addrsJson
                + ",\"nonce\":\"" + escapeJson(nonceHex)
                + "\",\"obfs\":\"" + escapeJson(obfsHex) + "\"}";

        String url = uri.httpBase() + "/v1/" + room + "/connect";
        HttpRequest req = HttpRequest.newBuilder()
                .uri(URI.create(url))
                .timeout(Duration.ofSeconds(15))
                .header("Authorization", "Bearer " + uri.token())
                .header("Content-Type", "application/json")
                .POST(HttpRequest.BodyPublishers.ofString(body, StandardCharsets.UTF_8))
                .build();

        HttpResponse<String> resp = HTTP.send(req, HttpResponse.BodyHandlers.ofString(StandardCharsets.UTF_8));
        if (resp.statusCode() < 200 || resp.statusCode() >= 300) {
            throw new IllegalStateException("Rendezvous connect failed (HTTP " + resp.statusCode() + "): " + resp.body());
        }

        List<String> serverAddrs = parseAddresses(resp.body());
        if (serverAddrs.isEmpty()) {
            throw new IllegalStateException("Rendezvous returned empty server addresses: " + resp.body());
        }
        return serverAddrs;
    }

    static List<String> parseAddresses(String json) {
        List<String> out = new ArrayList<>();
        Matcher arrMatcher = ADDRESSES_ARRAY.matcher(json);
        if (!arrMatcher.find()) {
            return out;
        }
        String inner = arrMatcher.group(1);
        Matcher strMatcher = QUOTED_STRING.matcher(inner);
        while (strMatcher.find()) {
            String val = strMatcher.group(1).trim();
            if (!val.isEmpty()) {
                out.add(val);
            }
        }
        return out;
    }

    private static String escapeJson(String s) {
        return s.replace("\\", "\\\\").replace("\"", "\\\"");
    }
}
