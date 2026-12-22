package bridge.core;

import com.google.gson.FieldNamingPolicy;
import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.Map;

/** JSON for the link: snake_case fields, and a {@code type} field naming each message, as serde writes them. */
public final class Json {
    private Json() {}

    public static final Gson GSON = new GsonBuilder().setFieldNamingPolicy(FieldNamingPolicy.LOWER_CASE_WITH_UNDERSCORES).create();

    private static final Map<Class<?>, String> TYPES = Map.ofEntries(
        Map.entry(Messages.Hello.class, "hello"),
        Map.entry(Messages.State.class, "state"),
        Map.entry(Messages.Online.class, "online"),
        Map.entry(Messages.Problem.class, "problem"),
        Map.entry(Messages.Recovered.class, "recovered"),
        Map.entry(Messages.Result.class, "result"),
        Map.entry(Messages.Goodbye.class, "goodbye"),
        Map.entry(Messages.Registry.class, "registry"),
        Map.entry(Messages.Command.class, "command"),
        Map.entry(Messages.Act.class, "act"));

    /** One message as JSON text, with its type first. */
    public static String encode(Object message) {
        return tree(message).toString();
    }

    static JsonObject tree(Object message) {
        String type = TYPES.get(message.getClass());
        if (type == null) {
            throw new IllegalArgumentException("not a message: " + message.getClass());
        }
        JsonObject out = new JsonObject();
        out.addProperty("type", type);
        GSON.toJsonTree(message).getAsJsonObject().entrySet().forEach(e -> out.add(e.getKey(), e.getValue()));
        return out;
    }

    /** Reads one message, of any type in {@link Messages} that has one. */
    public static Object decode(String text) {
        JsonObject obj = JsonParser.parseString(text).getAsJsonObject();
        JsonElement type = obj.remove("type");
        if (type == null) {
            throw new IllegalArgumentException("a message without a type");
        }
        Class<?> cls = TYPES.entrySet().stream().filter(e -> e.getValue().equals(type.getAsString())).map(Map.Entry::getKey)
            .findFirst().orElseThrow(() -> new IllegalArgumentException("unknown message type " + type.getAsString()));
        return GSON.fromJson(obj, cls);
    }
}
