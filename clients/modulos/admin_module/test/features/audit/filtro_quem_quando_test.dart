import 'package:admin_module/src/features/audit/presentation/widgets/filtro_quem_quando.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

/// "O que o agente de X fez ontem" é montado aqui: usuário, origem e período.
void main() {
  final agora = DateTime(2026, 3, 1, 15, 30);

  test('os períodos prontos cobrem dias inteiros e atravessam o mês', () {
    expect(PeriodoAuditoria.ontem.limites(agora), (
      DateTime(2026, 2, 28),
      DateTime(2026, 3, 1),
    ));
    expect(PeriodoAuditoria.hoje.limites(agora), (
      DateTime(2026, 3, 1),
      DateTime(2026, 3, 2),
    ));
    expect(PeriodoAuditoria.seteDias.limites(agora), (
      DateTime(2026, 2, 23),
      DateTime(2026, 3, 2),
    ));
    expect(PeriodoAuditoria.tudo.limites(agora), (null, null));
  });

  testWidgets('junta o usuário, a origem e o período escolhidos', (
    tester,
  ) async {
    var valor = const QuemQuando();
    var aplicado = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: StatefulBuilder(
            builder: (context, setState) => FiltroQuemQuando(
              valor: valor,
              agora: () => agora,
              onChanged: (v) => setState(() => valor = v),
              onSubmitted: () => aplicado++,
            ),
          ),
        ),
      ),
    );

    await tester.enterText(find.byType(TextFormField), '12a');
    expect(valor.userId, 12, reason: 'só dígitos entram');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    expect(aplicado, 1);

    await tester.tap(find.text('Pessoas e agentes'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Só agentes').last);
    await tester.pumpAndSettle();

    await tester.tap(find.text('Todo o período'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Ontem').last);
    await tester.pumpAndSettle();

    expect(valor.userId, 12);
    expect(valor.origem, 'mcp');
    expect(valor.inicio, DateTime(2026, 2, 28));
    expect(valor.fim, DateTime(2026, 3, 1));
    expect(find.text('28/02/2026'), findsOneWidget);

    await tester.enterText(find.byType(TextFormField), '');
    expect(valor.userId, isNull);

    // Desistir das datas volta para o que o filtro de fato aplica.
    await tester.tap(find.text('Ontem'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Escolher datas…').last);
    await tester.pumpAndSettle();
    await tester.tap(find.byType(CloseButton));
    await tester.pumpAndSettle();
    expect(valor.inicio, isNull);
    expect(find.text('Todo o período'), findsOneWidget);
    expect(find.text('Escolher datas…'), findsNothing);
  });
}
