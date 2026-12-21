package dev.akai.realms.protocol;

import java.net.URLDecoder;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.Map;

public record RealmUri(
        boolean tls,
        String token,
        String host,
        int port,
        String room,
        String fingerprint
) {
    public static boolean isRealmAddress(String raw) {
        if (raw == null) {
            return false;
        }
        String t = raw.trim().toLowerCase();
        return t.startsWith("realm://") || t.startsWith("realm+http://");
    }

    public static RealmUri parse(String raw) {
        if (raw == null || raw.trim().isEmpty()) {
            throw new IllegalArgumentException("Realm URI is empty");
        }
        String trimmed = raw.trim();
        boolean tls;
        String rest;
        if (trimmed.startsWith("realm://")) {
            tls = true;
            rest = trimmed.substring("realm://".length());
        } else if (trimmed.startsWith("realm+http://")) {
            tls = false;
            rest = trimmed.substring("realm+http://".length());
        } else if (trimmed.startsWith("https://")) {
            tls = true;
            rest = trimmed.substring("https://".length());
        } else if (trimmed.startsWith("http://")) {
            tls = false;
            rest = trimmed.substring("http://".length());
        } else {
            throw new IllegalArgumentException("Unsupported scheme: " + trimmed);
        }

        int hashIdx = rest.indexOf('#');
        if (hashIdx >= 0) {
            rest = rest.substring(0, hashIdx);
        }
        String query = "";
        int qIdx = rest.indexOf('?');
        if (qIdx >= 0) {
            query = rest.substring(qIdx + 1);
            rest = rest.substring(0, qIdx);
        }

        int slashIdx = rest.indexOf('/');
        String authority = slashIdx >= 0 ? rest.substring(0, slashIdx) : rest;
        String path = slashIdx >= 0 ? rest.substring(slashIdx + 1) : "";

        int atIdx = authority.lastIndexOf('@');
        String token = atIdx >= 0 ? authority.substring(0, atIdx) : "public";
        String hostPort = atIdx >= 0 ? authority.substring(atIdx + 1) : authority;
        if (hostPort.isEmpty()) {
            throw new IllegalArgumentException("Host is empty");
        }

        int defaultPort = tls ? 443 : 80;
        String host;
        int port;
        if (hostPort.startsWith("[")) {
            int close = hostPort.indexOf(']');
            if (close < 0) {
                throw new IllegalArgumentException("Unclosed IPv6 literal");
            }
            host = hostPort.substring(1, close);
            String after = hostPort.substring(close + 1);
            port = after.startsWith(":") ? Integer.parseInt(after.substring(1)) : defaultPort;
        } else {
            int colon = hostPort.lastIndexOf(':');
            if (colon >= 0) {
                host = hostPort.substring(0, colon);
                port = Integer.parseInt(hostPort.substring(colon + 1));
            } else {
                host = hostPort;
                port = defaultPort;
            }
        }

        if (host.isEmpty() || port < 1 || port > 65535) {
            throw new IllegalArgumentException("Invalid host or port");
        }

        String room = path.replaceAll("^/+|/+$", "");
        Map<String, String> params = parseQuery(query);
        String fp = params.getOrDefault("fp", "").trim();

        return new RealmUri(tls, token, host, port, room, fp);
    }

    private static Map<String, String> parseQuery(String query) {
        Map<String, String> out = new LinkedHashMap<>();
        if (query == null || query.isEmpty()) {
            return out;
        }
        for (String pair : query.split("&")) {
            if (pair.isEmpty()) {
                continue;
            }
            int eq = pair.indexOf('=');
            if (eq < 0) {
                out.put(URLDecoder.decode(pair, StandardCharsets.UTF_8), "");
            } else {
                String k = URLDecoder.decode(pair.substring(0, eq), StandardCharsets.UTF_8);
                String v = URLDecoder.decode(pair.substring(eq + 1), StandardCharsets.UTF_8);
                out.put(k, v);
            }
        }
        return out;
    }

    public String hostHeader() {
        boolean isDefault = (tls && port == 443) || (!tls && port == 80);
        String h = host.contains(":") ? "[" + host + "]" : host;
        return isDefault ? h : h + ":" + port;
    }

    public String httpBase() {
        return (tls ? "https://" : "http://") + hostHeader();
    }

    public String toFullUri(String overrideRoom, String overrideFp) {
        String r = (overrideRoom != null && !overrideRoom.isBlank()) ? overrideRoom.trim() : room;
        String f = (overrideFp != null && !overrideFp.isBlank()) ? overrideFp.trim() : fingerprint;
        String scheme = tls ? "realm://" : "realm+http://";
        String tok = (token != null && !token.isEmpty()) ? token + "@" : "";
        StringBuilder sb = new StringBuilder();
        sb.append(scheme).append(tok).append(hostHeader());
        if (r != null && !r.isEmpty()) {
            sb.append('/').append(r);
        }
        if (f != null && !f.isEmpty()) {
            sb.append("?fp=").append(URLEncoder.encode(f, StandardCharsets.UTF_8));
        }
        return sb.toString();
    }
}
