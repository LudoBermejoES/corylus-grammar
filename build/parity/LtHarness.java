// LanguageTool side of the parity comparison. Run with the distribution on the classpath:
//   java -cp "$LT/languagetool-server.jar:$LT/libs/*:$LT" LtHarness.java <inventory|check> <es|en-US>
// inventory: one JSON line per distinct rule id.
// check: reads {"id", "text"} lines, writes {"hits": [[from, to, [replacements]]]} in UTF-16 units.
import com.fasterxml.jackson.databind.ObjectMapper;
import org.languagetool.*;
import org.languagetool.rules.*;
import org.languagetool.rules.patterns.AbstractPatternRule;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;

public class LtHarness {
  static final ObjectMapper JSON = new ObjectMapper();

  static String plain(ExampleSentence e) {
    return e.getExample().replace("<marker>", "").replace("</marker>", "");
  }

  public static void main(String[] args) throws Exception {
    // LT and its libraries log to stdout; keep it for the JSON only
    PrintStream out = new PrintStream(new FileOutputStream(FileDescriptor.out), false, "UTF-8");
    System.setOut(System.err);
    JLanguageTool lt = new JLanguageTool(Languages.getLanguageForShortCode(args[1]));
    // a full id repeats when LT expands phrases into several rules
    Map<String, List<Rule>> byId = new LinkedHashMap<>();
    for (Rule r : lt.getAllRules()) byId.computeIfAbsent(r.getFullId(), k -> new ArrayList<>()).add(r);
    if (args[0].equals("inventory")) {
      inventory(byId, out);
    } else {
      // LT skips disabled rules even when called by name; enable them after reading the flags
      for (Rule r : lt.getAllRules()) {
        lt.enableRule(r.getId());
        lt.enableRuleCategory(r.getCategory().getId());
      }
      check(lt, byId, out);
    }
    out.flush();
  }

  static void inventory(Map<String, List<Rule>> byId, PrintStream out) throws Exception {
    for (Map.Entry<String, List<Rule>> entry : byId.entrySet()) {
      Rule first = entry.getValue().get(0);
      Map<String, List<String>> incorrect = new LinkedHashMap<>();
      Set<String> correct = new LinkedHashSet<>();
      for (Rule r : entry.getValue()) {
        for (IncorrectExample e : r.getIncorrectExamples()) incorrect.put(plain(e), e.getCorrections());
        for (CorrectExample e : r.getCorrectExamples()) correct.add(plain(e));
      }
      Map<String, Object> row = new LinkedHashMap<>();
      row.put("id", entry.getKey());
      row.put("copies", entry.getValue().size());
      row.put("rule_id", first.getId());
      row.put("category", first.getCategory().getId().toString());
      row.put("off", first.isDefaultOff() || first.getCategory().isDefaultOff());
      row.put("tags", first.getTags().stream().map(String::valueOf).toList());
      row.put("java", !(first instanceof AbstractPatternRule));
      row.put("source", first instanceof AbstractPatternRule p ? p.getSourceFile() : null);
      row.put("incorrect", incorrect.entrySet().stream()
          .map(e -> Map.of("text", e.getKey(), "corrections", e.getValue())).toList());
      row.put("correct", correct);
      out.println(JSON.writeValueAsString(row));
    }
  }

  static void check(JLanguageTool lt, Map<String, List<Rule>> byId, PrintStream out) throws Exception {
    BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
    for (String line; (line = in.readLine()) != null; ) {
      Map<?, ?> request = JSON.readValue(line, Map.class);
      List<Rule> rules = byId.get((String) request.get("id"));
      if (rules == null) throw new IllegalArgumentException("unknown rule " + request.get("id"));
      List<AnalyzedSentence> sentences = lt.analyzeText((String) request.get("text"));
      List<Object> hits = new ArrayList<>();
      // calling the rules directly: no other rule can suppress them, default-off ones included
      List<Rule> perSentence = new ArrayList<>();
      for (Rule r : rules) {
        if (r instanceof TextLevelRule t) {
          for (RuleMatch m : t.match(sentences)) hits.add(hit(m, 0));
        } else {
          perSentence.add(r);
        }
      }
      int offset = 0;
      for (AnalyzedSentence s : sentences) {
        if (!perSentence.isEmpty()) {
          for (RuleMatch m : lt.checkAnalyzedSentence(JLanguageTool.ParagraphHandling.NORMAL, perSentence, s)) {
            hits.add(hit(m, offset));
          }
        }
        offset += s.getText().length();
      }
      out.println(JSON.writeValueAsString(Map.of("hits", hits)));
      out.flush();
    }
  }

  static List<Object> hit(RuleMatch m, int offset) {
    return List.of(m.getFromPos() + offset, m.getToPos() + offset, m.getSuggestedReplacements());
  }
}
