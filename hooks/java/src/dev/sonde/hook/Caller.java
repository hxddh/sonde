// sonde: the AWS SDK for Java 2 interceptor (a global one, from
// software/amazon/awssdk/global/handlers/execution.interceptors) that adds
// x-sonde-caller: <file>:<line> <method> to each request to sonde, before it
// is signed: the first frame of the program's own code, then " < " and the own
// frame that called it when that one is in another file; x-sonde-path (every own
// frame, innermost first) and x-sonde-pid. sonde reads them and never forwards
// them to the store.
package dev.sonde.hook;

import java.net.URI;
import software.amazon.awssdk.core.interceptor.Context;
import software.amazon.awssdk.core.interceptor.ExecutionAttributes;
import software.amazon.awssdk.core.interceptor.ExecutionInterceptor;
import software.amazon.awssdk.http.SdkHttpRequest;

public final class Caller implements ExecutionInterceptor {
    private final String host;
    private final int port;

    public Caller() {
        String h = null;
        int p = -1;
        try {
            String e = System.getenv("AWS_ENDPOINT_URL");
            if (e != null && !e.isEmpty()) {
                URI u = URI.create(e);
                h = u.getHost();
                p = u.getPort() != -1 ? u.getPort() : ("https".equals(u.getScheme()) ? 443 : 80);
            }
        } catch (Throwable t) {
            h = null;
        }
        host = h;
        port = p;
    }

    @Override
    public SdkHttpRequest modifyHttpRequest(Context.ModifyHttpRequest context, ExecutionAttributes attributes) {
        SdkHttpRequest r = context.httpRequest();
        try {
            if (host == null || !toSonde(r)) {
                return r;
            }
            StackTraceElement[] stack = new Throwable().getStackTrace();
            String place = Place.of(stack);
            return place == null ? r : withHeaders(r, place, Place.way(stack, 100), Place.pid());
        } catch (Throwable t) {
            return r;
        }
    }

    // toBuilder() and build() are generic in the SDK (their erased types are
    // its builder interfaces'): called through those public interfaces, not
    // compiled against them
    private static SdkHttpRequest withHeaders(SdkHttpRequest r, String place, String way, String pid) throws Exception {
        ClassLoader l = r.getClass().getClassLoader();
        Class<?> builder = Class.forName("software.amazon.awssdk.http.SdkHttpRequest$Builder", false, l);
        Object b = SdkHttpRequest.class.getMethod("toBuilder").invoke(r);
        java.lang.reflect.Method put = builder.getMethod("putHeader", String.class, String.class);
        put.invoke(b, "x-sonde-caller", place);
        if (way != null && !way.equals(place)) {
            put.invoke(b, "x-sonde-path", way);
        }
        if (pid != null) {
            put.invoke(b, "x-sonde-pid", pid);
        }
        return (SdkHttpRequest) builder.getMethod("build").invoke(b);
    }

    // only requests to sonde carry the header: never one to another store
    private boolean toSonde(SdkHttpRequest r) {
        String h = r.host();
        int p = r.port();
        return p == port && h != null && (h.equals(host) || h.endsWith("." + host));
    }
}
