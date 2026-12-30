// O app do tenant de verdade (bootstrap, login, rotas, módulos, gRPC, motor
// local, runner do Windows) contra um servidor falso na própria máquina.
//
//   flutter test integration_test -d windows
//
// Variáveis lidas do ambiente: PRINTS_DIR (onde gravar os prints) e
// SMARTCORE_UPDATE_INTERVALO_S (o aviso de versão nova só aparece depois de um
// intervalo do vigia, que por padrão é de 5 min; o CI usa 3 s).
import 'dart:io';

import 'package:dependencies_module/dependencies_module.dart';
import 'package:file_picker/file_picker.dart';
import 'package:file_picker/src/platform/file_picker_platform_interface.dart'; // ignore: implementation_imports
import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:media_kit/media_kit.dart';
import 'package:operacional_module/operacional_module.dart'
    show AvatarDoContato;
import 'package:smart_core_tenant/bootstrap.dart';
import 'package:smart_core_tenant/platform/update_checker.dart';

import 'apoio/conducao.dart';
import 'apoio/servidor_falso.dart';

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
  // Toque que não acerta o alvo é falha, e não aviso perdido no log.
  WidgetController.hitTestWarningShouldBeFatal = true;

  final servidor = ServidorFalso();
  final admin = servidor.admin;

  setUpAll(() async {
    MediaKit.ensureInitialized();
    await servidor.subir(foto: await desenharFoto());
  });
  setUp(servidor.reiniciar);
  tearDown(() => GetIt.instance.reset());
  tearDownAll(() async {
    debugPrint('RPCs sem resposta no servidor falso: ${admin.semResposta}');
    await servidor.parar();
  });

  /// Sobe o app e entra pela tela de login, até o quadro.
  Future<void> abrirApp(
    WidgetTester tester, {
    String updateFeedUrl = '',
    UpdateChecker? atualizador,
  }) async {
    await bootstrap(
      AppConfig(
        flavor: AppFlavor.dev,
        apiEndpoint: servidor.endpoint,
        mcpEndpoint: 'http://127.0.0.1/mcp',
      ),
      updateFeedUrl: updateFeedUrl,
      atualizador: atualizador,
    );
    await escrever(tester, campo('E-mail ou Usuário'), 'dono@exemplo.com');
    await escrever(tester, campo('Senha'), AuthFalso.senha);
    void diag(String fase) {
      final campos = [
        for (final e in tester.stateList<EditableTextState>(find.byType(EditableText)))
          '${identityHashCode(e)}:${e.textEditingValue.text.length}:${e.widget.focusNode.hasPrimaryFocus}',
      ];
      debugPrint('DIAG ${DateTime.now()} $fase campos=$campos ciclo=${tester.binding.lifecycleState} '
          'textos=${tester.widgetList<Text>(find.byType(Text)).map((t) => t.data).take(12).toList()}');
    }
    diag('antes de entrar');
    await tocar(tester, find.text('Entrar'));
    for (var i = 0; i < 12; i++) {
      diag('depois $i');
      await tester.pump(const Duration(milliseconds: 250));
    }
    await esperar(tester, find.text('Ana Modelo'));
  }

  Future<void> irPara(WidgetTester tester, String item, Finder chegou) async {
    await tocar(tester, find.byType(DrawerButton));
    await tocar(tester, find.widgetWithText(ListTile, item));
    await esperar(tester, chegou);
    await assentar(tester);
  }

  /// Abre a conversa e recolhe a ficha: nesta largura ela é uma gaveta por cima
  /// das mensagens.
  Future<void> abrirConversa(WidgetTester tester) async {
    await tocar(tester, find.text('Ana Modelo'));
    await esperar(tester, find.text(AdminFalso.mensagens.last.$3));
    await tocar(tester, find.byIcon(Icons.info));
    await esperar(tester, find.byIcon(Icons.info_outline));
  }

  /// Um cenário por item. Falhando, o print mostra a tela em que parou.
  void cenario(
    String arquivo,
    String nome,
    Future<void> Function(WidgetTester) corpo,
  ) => testWidgets(nome, (tester) async {
    try {
      await corpo(tester);
      await imprimir(tester, arquivo);
    } catch (_) {
      await imprimir(tester, 'FALHA-$arquivo');
      rethrow;
    }
  }, timeout: const Timeout(Duration(minutes: 3)));

  cenario('1-importar-arquivo', '1. importa um arquivo de contatos', (
    tester,
  ) async {
    final arquivo =
        File(
          '${Directory.systemTemp.path}${Platform.pathSeparator}'
          'contatos-ficticios.csv',
        )..writeAsStringSync(
          'Nome,Telefone\n'
          'Carla Fictícia,5511900000011\n'
          'Diego Inventado,5511900000012\n',
        );
    addTearDown(arquivo.deleteSync);
    // A janela "Abrir" é do Windows e nenhum teste do Flutter a alcança: só a
    // escolha é trocada; o arquivo e a leitura dele são de verdade.
    final original = FilePickerPlatform.instance;
    final seletor = _SeletorDeArquivo(arquivo);
    FilePickerPlatform.instance = seletor;
    addTearDown(() => FilePickerPlatform.instance = original);

    await abrirApp(tester);
    await irPara(tester, 'Contatos', find.text('3 contatos'));
    await tocar(tester, find.byKey(const ValueKey('importar-arquivo')));
    await esperar(tester, find.text('Novos: 2'));
    expect(seletor.extensoes, ['vcf', 'csv']);
    expect(find.text('Carla Fictícia'), findsNothing);
    await imprimir(tester, '1-importar-arquivo-previa');

    await tocar(tester, find.text('Importar 2 contatos'));
    await esperar(tester, find.text('Carla Fictícia'));
    expect(find.text('5 contatos'), findsOneWidget);
    expect(find.text('Arquivo'), findsNWidgets(2));
    expect(find.textContaining('Importação concluída: 2 novos'), findsOneWidget);
    final [previa, gravacao] = admin.importacoes;
    expect(previa.simulacao, isTrue);
    expect(gravacao.simulacao, isFalse);
    expect(gravacao.conteudo, arquivo.readAsBytesSync());
  });

  cenario('2-foto-nao-atender', '2. mostra a foto na lista "Não atender"', (
    tester,
  ) async {
    await abrirApp(tester);
    await irPara(tester, 'Não atender', find.text('Contador Fictício'));

    Finder linha(String nome) => find.widgetWithText(ListTile, nome);
    Iterable<RawImage> fotos(String nome) => tester
        .widgetList<RawImage>(
          find.descendant(
            of: find.descendant(
              of: linha(nome),
              matching: find.byType(AvatarDoContato),
            ),
            matching: find.byType(RawImage),
          ),
        )
        .where((i) => i.image != null);
    await esperarAte(
      tester,
      () => fotos('Contador Fictício').isNotEmpty,
      oQue: 'a foto decodificada na linha',
    );
    expect(servidor.fotosServidas, greaterThan(0));
    // Quem não tem foto fica com as iniciais.
    expect(fotos('Fornecedor Inventado'), isEmpty);
    expect(find.text('FI'), findsOneWidget);
  });

  cenario('3-cnpj', '3. preenche o cliente pelo CNPJ e grava', (tester) async {
    await abrirApp(tester);
    await irPara(tester, 'Clientes', find.text('Novo cliente'));
    await tocar(tester, find.text('Novo cliente'));

    FilledButton buscar() =>
        tester.widget(find.byKey(const ValueKey('buscar-cnpj')));
    await escrever(tester, campo('CNPJ (opcional)'), '00.000.000/0001-92');
    expect(buscar().onPressed, isNull, reason: 'dígito verificador errado');
    await escrever(tester, campo('CNPJ (opcional)'), '00.000.000/0001-91');
    await tocar(tester, find.byKey(const ValueKey('buscar-cnpj')));
    await esperar(tester, find.byKey(const ValueKey('cartao-cnpj')));

    for (final (rotulo, valor) in [
      ('Nome fantasia', 'Gráfica de Mentira'),
      ('Razão social (opcional)', 'EMPRESA FICTICIA LTDA'),
      ('E-mail', 'contato@exemplo.com'),
      ('Logradouro', 'Rua Inventada'),
      ('Cidade', 'São Paulo'),
      ('UF', 'SP'),
    ]) {
      expect(textoDo(tester, campo(rotulo)), valor, reason: rotulo);
    }
    await imprimir(tester, '3-cnpj-preenchido');

    await tocar(tester, find.text('Cadastrar'));
    await esperar(tester, find.text('Gráfica de Mentira'));
    final gravado = admin.clientesCriados.single;
    expect(gravado.anexarCartaoCnpj, isTrue);
    expect(gravado.dados.razaoSocial, 'EMPRESA FICTICIA LTDA');
    expect(gravado.dados.cidade, 'São Paulo');
  });

  cenario('4-correcao', '4. corrige a escrita e sublinha o erro', (
    tester,
  ) async {
    await abrirApp(tester);
    await abrirConversa(tester);
    final mensagem = campo('Digite uma mensagem…');

    // A correção automática, ao terminar a palavra.
    await escrever(tester, mensagem, 'nao');
    await escrever(tester, mensagem, 'nao ');
    expect(textoDo(tester, mensagem), 'Não ');

    // O sublinhado vem do corretor do Windows, pelo canal do runner. A frase
    // continua depois do erro: a palavra em que o cursor está não é marcada.
    const texto = 'Não recebi o pagamemto ainda';
    const errada = 'pagamemto';
    await escrever(tester, mensagem, texto);
    final editavel = tester.state<EditableTextState>(
      find.descendant(of: mensagem, matching: find.byType(EditableText)),
    );
    await esperarAte(
      tester,
      () => _sublinhadas(editavel).isNotEmpty,
      oQue: 'o sublinhado (o Windows tem o dicionário pt-BR?)',
    );
    expect(_sublinhadas(editavel), [errada]);

    // Botão direito na palavra: a correção do dicionário entra no lugar dela.
    final inicio = texto.indexOf(errada);
    final desenho = editavel.renderEditable;
    final caixa = desenho
        .getBoxesForSelection(
          TextSelection(baseOffset: inicio, extentOffset: inicio + errada.length),
        )
        .first;
    await tester.tapAt(
      desenho.localToGlobal(caixa.toRect().center),
      buttons: kSecondaryButton,
    );
    await esperar(tester, find.text('pagamento'));
    await imprimir(tester, '4-correcao-sublinhado');
    await tocar(tester, find.text('pagamento'));
    expect(textoDo(tester, mensagem), 'Não recebi o pagamento ainda');
  });

  cenario('5-encaminhar', '5. encaminha várias mensagens de uma vez', (
    tester,
  ) async {
    await abrirApp(tester);
    await abrirConversa(tester);
    final [m1, m2, _, m4] = AdminFalso.mensagens;

    // Marcadas fora de ordem: têm de sair na ordem da conversa.
    await tocar(tester, find.text(m4.$3), botao: kSecondaryButton);
    await tocar(tester, find.text('Selecionar'));
    await tocar(tester, find.text(m1.$3));
    await tocar(tester, find.text(m2.$3));
    expect(find.text('3 selecionadas'), findsOneWidget);
    await imprimir(tester, '5-encaminhar-selecao');

    await tocar(tester, find.text('Encaminhar'));
    await esperar(tester, find.text('Encaminhar 3 mensagens'));
    await tocar(tester, find.byKey(const ValueKey('destino-21')));
    await tocar(tester, find.byKey(const ValueKey('destino-23')));
    await imprimir(tester, '5-encaminhar-destinos');
    await tocar(tester, find.text('Encaminhar para 2 atendimentos'));

    await esperar(
      tester,
      find.text('Encaminhando 3 mensagens para 2 atendimentos'),
    );
    final pedido = admin.encaminhamentos.single;
    expect(pedido.mensagemIds, [m1.$1, m2.$1, m4.$1]);
    expect(pedido.atendimentoIds, [21, 23]);
    expect(pedido.actionId, isNotEmpty);
    expect(find.text('3 selecionadas'), findsNothing);
  });

  cenario('6-bot', '6. desliga o bot de um contato e depois de todos', (
    tester,
  ) async {
    await abrirApp(tester);
    await irPara(tester, 'Contatos', find.text('3 contatos'));
    List<bool> bots() => [
      for (final id in [1, 2, 3])
        tester.widget<Switch>(find.byKey(ValueKey('ia-contato-$id'))).value,
    ];
    expect(bots(), [true, true, true]);

    await tocar(tester, find.byKey(const ValueKey('ia-contato-1')));
    await esperarAte(
      tester,
      () => admin.iaDeContato.isNotEmpty,
      oQue: 'o pedido do contato',
    );
    expect(admin.iaDeContato.single.id, 1);
    expect(admin.iaDeContato.single.habilitado, isFalse);
    expect(bots(), [false, true, true]);
    await imprimir(tester, '6-bot-de-um-contato');

    await tocar(tester, find.byKey(const ValueKey('menu-ia-em-lote')));
    await tocar(tester, find.text('Desativar IA de todos'));
    // O número vem da prévia: o que já estava desligado não conta.
    await esperar(tester, find.text('Desligar a IA de 2 contatos?'));
    await imprimir(tester, '6-bot-de-todos-previa');
    await tocar(tester, find.byKey(const ValueKey('confirmar-ia-em-lote')));
    await esperarAte(
      tester,
      () => !bots().contains(true),
      oQue: 'todos os interruptores desligados',
    );
    final [previa, gravacao] = admin.iaEmLote;
    expect(previa.simulacao, isTrue);
    expect(gravacao.simulacao, isFalse);
    expect(gravacao.esperado, 2);
  });

  cenario('8-juntar', '8. junta dois contatos', (tester) async {
    await abrirApp(tester);
    await irPara(tester, 'Contatos', find.text('3 contatos'));
    // Começa pelo mais novo: quem fica é o cadastro mais antigo.
    await tocar(tester, find.byKey(const ValueKey('juntar-2')));
    expect(find.byKey(const ValueKey('faixa-juntar')), findsOneWidget);
    await tocar(tester, find.byKey(const ValueKey('juntar-1')));
    await esperar(tester, find.text('Juntar em Ana Modelo'));
    await tocar(tester, find.byKey(const ValueKey('escolha-cargo-unido')));
    await imprimir(tester, '8-juntar-previa');

    await tocar(tester, find.byKey(const ValueKey('confirmar-juncao')));
    await esperar(tester, find.text('2 contatos'));
    final pedido = admin.juncoes.single;
    expect((pedido.principalId, pedido.unidoId), (1, 2));
    expect(pedido.camposDoUnido, ['cargo']);
    expect(pedido.resumo, 'previa-1-2');
    expect(find.text('Ana M. (celular novo)'), findsNothing);
    expect(find.text('Gerente de compras'), findsOneWidget);
    expect(find.textContaining('Contatos juntados.'), findsOneWidget);
  });

  // Por último: o vigia de versão continua vivo até o processo acabar.
  cenario('7-atualizacao', '7. avisa da versão nova do app', (tester) async {
    admin.versaoPublicada = '9.9.9-beta.2';
    // O ciclo com o Velopack instalado (baixar, aplicar, reabrir) é provado no
    // release-windows.yml; aqui o app não está instalado pelo Setup.
    final velopack = _VelopackFalso();
    const feed = 'http://127.0.0.1/feed/beta';
    await abrirApp(
      tester,
      updateFeedUrl: feed,
      atualizador: UpdateChecker(
        gateway: velopack,
        feedUrl: feed,
        suportado: true,
      ),
    );
    await esperar(tester, find.text('Nova atualização disponível'));
    expect(find.textContaining('na versão 9.9.9-beta.2'), findsOneWidget);
    expect(admin.canaisConsultados, contains('beta'));
    expect(velopack.aplicacoes, 0, reason: 'só reinicia se a pessoa pedir');
    // O aviso empurra o quadro, não o cobre.
    expect(find.text('Ana Modelo').hitTestable(), findsOneWidget);
    await imprimir(tester, '7-atualizacao-aviso');

    await tocar(tester, find.text('Depois'));
    expect(find.text('Nova atualização disponível'), findsNothing);
    await imprimir(tester, '7-atualizacao-adiada');
    await tocar(tester, find.text('Atualização disponível'));
    await esperarAte(
      tester,
      () => velopack.aplicacoes == 1,
      oQue: 'o pedido para instalar',
    );
  });
}

/// As palavras com o sublinhado ondulado, como estão pintadas no campo.
List<String> _sublinhadas(EditableTextState campo) {
  final achadas = <String>[];
  campo.renderEditable.text?.visitChildren((span) {
    if (span is TextSpan &&
        span.text != null &&
        span.style?.decorationStyle == TextDecorationStyle.wavy) {
      achadas.add(span.text!);
    }
    return true;
  });
  return achadas;
}

class _SeletorDeArquivo extends FilePickerPlatform {
  _SeletorDeArquivo(this.arquivo);

  final File arquivo;
  List<String>? extensoes;

  @override
  Future<FilePickerResult?> pickFiles({
    String? dialogTitle,
    String? initialDirectory,
    FileType type = FileType.any,
    List<String>? allowedExtensions,
    Function(FilePickerStatus)? onFileLoading,
    int compressionQuality = 0,
    bool allowMultiple = false,
    bool withData = false,
    bool withReadStream = false,
    bool lockParentWindow = false,
    bool readSequential = false,
    bool cancelUploadOnWindowBlur = true,
  }) async {
    extensoes = allowedExtensions;
    final bytes = await arquivo.readAsBytes();
    return FilePickerResult([
      PlatformFile(
        path: arquivo.path,
        name: arquivo.uri.pathSegments.last,
        size: bytes.length,
        bytes: withData ? bytes : null,
      ),
    ]);
  }
}

class _VelopackFalso implements VelopackGateway {
  int aplicacoes = 0;

  @override
  bool get instalado => true;

  @override
  Future<void> inicializar(String feedUrl) async {}

  /// Em dia na abertura: a versão nova sai com o app já aberto.
  @override
  Future<bool> haAtualizacao() async => false;

  @override
  Future<String?> baixarAtualizacao() async => '9.9.9-beta.2';

  @override
  Future<String> versaoInstalada() async => '9.9.9-beta.1';

  @override
  Future<void> atualizarEReiniciar() async => aplicacoes++;
}
