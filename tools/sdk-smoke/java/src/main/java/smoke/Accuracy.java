// The cases of tools/accuracy, as a Java program does them: Accuracy NAME PREFIX
package smoke;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;
import java.util.function.IntConsumer;
import java.util.stream.IntStream;

import software.amazon.awssdk.awscore.exception.AwsServiceException;
import software.amazon.awssdk.core.ResponseBytes;
import software.amazon.awssdk.core.sync.RequestBody;
import software.amazon.awssdk.services.s3.S3Client;
import software.amazon.awssdk.services.s3.model.*;

public class Accuracy {
    static final String BUCKET = "demo";
    static final int[] ROWS = {1, 2, 3, 4};
    static final String LARGE = "x".repeat(70 << 10);
    static S3Client s3 = S3Client.create();

    static PutObjectResponse put(String key, String body, Consumer<PutObjectRequest.Builder> with) {
        return s3.putObject(b -> with.accept(b.bucket(BUCKET).key(key)), RequestBody.fromString(body));
    }

    static PutObjectResponse put(String key, String body) {
        return put(key, body, b -> { });
    }

    static ResponseBytes<GetObjectResponse> get(String key) {
        return s3.getObjectAsBytes(b -> b.bucket(BUCKET).key(key));
    }

    /** A key's text and its ETag; none where there is no such key. */
    static String[] load(String key) {
        try {
            var r = get(key);
            return new String[] {r.asUtf8String(), r.response().eTag()};
        } catch (NoSuchKeyException e) {
            return null;
        }
    }

    static Consumer<PutObjectRequest.Builder> on(String[] read) {
        return b -> {
            if (read == null) b.ifNoneMatch("*");
            else b.ifMatch(read[1]);
        };
    }

    static void atOnce(int n, IntConsumer f) {
        IntStream.range(0, n).parallel().forEach(f);
    }

    static List<String> words(String text) {
        return new ArrayList<>(text.isBlank() ? List.of() : Arrays.asList(text.split(" ")));
    }

    static final Map<String, Consumer<String>> CASES = new LinkedHashMap<>();

    static {
        CASES.put("config-read-each-time", t -> {
            put(t + "conf.json", "1");
            for (int i = 0; i < 40; i++) get(t + "conf.json");
        });
        CASES.put("config-watched-with-its-etag", t -> {
            String etag = put(t + "conf.json", "1").eTag();
            for (int i = 0; i < 40; i++) {
                try {
                    s3.getObjectAsBytes(b -> b.bucket(BUCKET).key(t + "conf.json").ifNoneMatch(etag));
                } catch (AwsServiceException e) {
                    if (e.statusCode() != 304) throw e;
                }
            }
        });
        CASES.put("a-head-before-every-get", t -> {
            atOnce(20, i -> put(t + "in/" + i + ".json", "" + i));
            for (int i = 0; i < 20; i++) {
                String k = t + "in/" + i + ".json";
                s3.headObject(b -> b.bucket(BUCKET).key(k));
                get(k);
            }
        });
        CASES.put("sizes-asked-and-a-few-read", t -> {
            atOnce(40, i -> put(t + "in/" + i + ".json", "" + i));
            for (int i = 0; i < 40; i++) {
                String k = t + "in/" + i + ".json";
                s3.headObject(b -> b.bucket(BUCKET).key(k));
                if (i % 10 == 0) get(k);
            }
        });
        CASES.put("one-object-a-record", t -> {
            for (int i = 0; i < 120; i++) put(t + "events/" + i + ".json", "x".repeat(200));
        });
        CASES.put("records-in-one-file", t -> put(t + "events.jsonl", ("x".repeat(200) + "\n").repeat(120)));
        CASES.put("deletes-one-at-a-time", t -> {
            atOnce(40, i -> put(t + "tmp/" + i, LARGE));
            for (int i = 0; i < 40; i++) {
                String k = t + "tmp/" + i;
                s3.deleteObject(b -> b.bucket(BUCKET).key(k));
            }
        });
        CASES.put("deletes-in-one-request", t -> {
            atOnce(40, i -> put(t + "tmp/" + i, LARGE));
            var all = IntStream.range(0, 40).mapToObj(i -> ObjectIdentifier.builder().key(t + "tmp/" + i).build()).toList();
            s3.deleteObjects(b -> b.bucket(BUCKET).delete(d -> d.objects(all)));
        });
        CASES.put("a-counter-written-back-blind", t -> {
            for (int i = 0; i < 6; i++) {
                String[] r = load(t + "count");
                put(t + "count", "" + (r == null ? 1 : Integer.parseInt(r[0]) + 1));
            }
        });
        CASES.put("a-counter-written-back-on-its-etag", t -> {
            for (int i = 0; i < 6; i++) {
                String[] r = load(t + "count");
                put(t + "count", "" + (r == null ? 1 : Integer.parseInt(r[0]) + 1), on(r));
            }
        });
        CASES.put("job-keeps-a-total-and-a-state-apart", t -> {
            String[] state = load(t + "state");
            List<String> done = words(state == null ? "" : state[0]);
            for (int n : ROWS) {
                if (done.contains("" + n)) continue;
                put(t + "out/" + n + ".json", "" + n);
                String[] total = load(t + "total");
                put(t + "total", "" + ((total == null ? 0 : Integer.parseInt(total[0])) + n));
                done.add("" + n);
                put(t + "state", String.join(" ", done));
            }
        });
        CASES.put("job-keeps-the-total-with-what-it-counts", t -> {
            for (int n : ROWS) {
                put(t + "out/" + n + ".json", "" + n);
                while (true) {
                    String[] r = load(t + "state");
                    // the rows counted; their total is worked out from them
                    List<String> done = words(r == null ? "" : r[0]);
                    if (done.contains("" + n)) break;
                    done.add("" + n);
                    done.sort(null);
                    try {
                        put(t + "state", String.join(" ", done), on(r));
                        break;
                    } catch (AwsServiceException e) {
                        if (e.statusCode() != 412 && e.statusCode() != 409) throw e;
                    }
                }
            }
        });
        CASES.put("job-marks-a-row-done-before-it-is", t -> {
            for (int n : ROWS) {
                try {
                    put(t + "done/" + n, "1", on(null));
                } catch (AwsServiceException e) {
                    if (e.statusCode() != 412) throw e;
                    continue;
                }
                put(t + "out/" + n + ".json", "" + n);
            }
        });
        CASES.put("job-names-its-outputs-by-their-input", t -> {
            for (int n : ROWS) put(t + "out/part-" + n + ".json", "" + n * n);
        });
        CASES.put("errors-swallowed", t -> {
            s3 = S3Client.builder().overrideConfiguration(c -> c.retryStrategy(r -> r.maxAttempts(1))).build();
            for (int n : ROWS) {
                try {
                    put(t + "out/" + n + ".json", "" + n);
                } catch (AwsServiceException e) {
                    System.out.println("skipped " + n);
                }
            }
        });
        CASES.put("errors-left-to-the-sdk", t -> {
            for (int n : ROWS) put(t + "out/" + n + ".json", "" + n);
        });
    }

    public static void main(String[] args) {
        CASES.get(args[0]).accept(args[1]);
    }
}
