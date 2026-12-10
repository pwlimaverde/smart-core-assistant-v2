import 'dart:developer' as developer;

/// O que o app sabe pedir ao Velopack. A implementação real
/// (`auto_update_native.dart`) chama o `velopack_flutter`; os testes passam
/// uma falsa — assim a decisão "atualiza ou não" roda em qualquer plataforma,
/// sem FFI.
abstract interface class VelopackGateway {
  /// `true` quando o app roda da instalação do Velopack
  /// (`%LocalAppData%\SmartCoreTenant\current\…`, com o `Update.exe` na pasta
  /// de cima). `flutter run` e o zip do build não têm.
  bool get instalado;

  /// Carrega a biblioteca Rust e configura o feed. Os hooks do Setup
  /// (`--veloapp-install`, `--veloapp-uninstall`…) são tratados aqui dentro:
  /// nesses casos o processo termina antes de retornar.
  Future<void> inicializar(String feedUrl);

  /// Consulta `{feedUrl}/releases.{canal}.json`. O canal vem da instalação
  /// (o `vpk pack --channel` gravou `beta` ou `stable` no app instalado).
  Future<bool> haAtualizacao();

  /// Consulta o feed e, havendo versão nova, baixa o pacote para a pasta
  /// `packages` do Velopack, sem aplicar. Devolve a versão baixada, ou `null`
  /// se o feed não tem nada mais novo. O app segue aberto; depois,
  /// [atualizarEReiniciar] encontra o arquivo já baixado e só aplica. Se o app
  /// sair antes, o Velopack aplica o pacote pendente na próxima abertura.
  Future<String?> baixarAtualizacao();

  /// A versão instalada, como o Velopack a conhece (`current\sq.version`).
  Future<String> versaoInstalada();

  /// Baixa o pacote (se ainda não estiver baixado), aplica e reinicia o app na
  /// versão nova. Se der certo, o processo atual termina aqui dentro.
  Future<void> atualizarEReiniciar();
}

/// Desfecho de uma checagem — vai para o log e para os testes.
enum ResultadoAtualizacao {
  /// Plataforma sem Velopack (Web) ou feed não configurado.
  ignorado,

  /// O app não foi instalado pelo Setup do Velopack. Não há o que atualizar.
  naoInstalado,

  /// Feed consultado; já está na versão mais nova.
  emDia,

  /// Havia versão nova; o pacote foi baixado e espera a hora de aplicar.
  baixada,

  /// Havia versão nova; download + aplicação disparados.
  atualizando,

  /// Outra checagem, download ou aplicação já está em curso. Nada foi feito:
  /// duas ao mesmo tempo disputariam a trava do Velopack e o mesmo pacote.
  emAndamento,

  /// Rede, feed inválido, pacote corrompido... O app segue na versão atual.
  falhou,
}

/// Prazo da consulta ao feed (`releases.{canal}.json`, ~1 KB).
const _prazoDoFeed = Duration(seconds: 10);

/// Prazo do download do pacote (~45 MB) em segundo plano.
const _prazoDoDownload = Duration(minutes: 15);

/// Auto-update do app desktop (D6).
///
/// Três usos:
/// - [verificar], pelo `bootstrap` ANTES do `runApp`: carrega o Velopack (os
///   hooks do Setup encerram o processo antes de qualquer UI), consulta o feed
///   e, havendo versão nova, atualiza e reinicia sem perguntar — ninguém está
///   usando o app ainda;
/// - [baixarSeHouver] e [aplicar], pelo `VigiaDeVersao`, com o app aberto:
///   baixa em segundo plano e só reinicia quando ninguém é interrompido.
///
/// Uma operação por vez (as três dividem a mesma guarda): a checagem do boot,
/// a do vigia e o clique em "Reiniciar agora" nunca disputam o mesmo pacote.
/// Uma falha nunca derruba o app — só fica no log, e a próxima tentativa vem
/// sozinha.
class UpdateChecker {
  UpdateChecker({
    required this.gateway,
    required this.feedUrl,
    required this.suportado,
  });

  final VelopackGateway gateway;

  /// Base do feed (`https://releases…/feed/beta`). Vazio desliga a checagem.
  final String feedUrl;

  /// `true` só no desktop Windows.
  final bool suportado;

  ResultadoAtualizacao? _preparo;
  bool _pronto = false;
  bool _ocupado = false;

  /// Inicializa o Velopack. Devolve `null` quando está pronto para checar, ou
  /// o motivo de não checar.
  Future<ResultadoAtualizacao?> preparar() async {
    if (_pronto) return null;
    if (_preparo != null) return _preparo;
    if (!suportado || feedUrl.isEmpty) {
      return _preparo = ResultadoAtualizacao.ignorado;
    }
    if (!gateway.instalado) {
      _log('app fora da instalação do Velopack — sem auto-update');
      return _preparo = ResultadoAtualizacao.naoInstalado;
    }
    try {
      await gateway.inicializar(feedUrl);
      _pronto = true;
      return null;
    } catch (e) {
      _log('Velopack não inicializou: $e');
      return _preparo = ResultadoAtualizacao.falhou;
    }
  }

  /// Consulta o feed e, havendo versão nova, atualiza e reinicia.
  Future<ResultadoAtualizacao> verificar() => _sozinho(() async {
    if (!await gateway.haAtualizacao().timeout(_prazoDoFeed)) {
      _log('feed $feedUrl: app em dia');
      return ResultadoAtualizacao.emDia;
    }
    _log('feed $feedUrl: versão nova — baixando e aplicando');
    await gateway.atualizarEReiniciar();
    return ResultadoAtualizacao.atualizando;
  });

  /// Consulta o feed e, havendo versão nova, só baixa o pacote. O app segue
  /// aberto; quem chamou decide quando [aplicar].
  ///
  /// Com [ResultadoAtualizacao.baixada], a versão fica em [versaoBaixada].
  Future<ResultadoAtualizacao> baixarSeHouver() => _sozinho(() async {
    final versao = await gateway.baixarAtualizacao().timeout(_prazoDoDownload);
    if (versao == null) {
      _log('feed $feedUrl: app em dia');
      return ResultadoAtualizacao.emDia;
    }
    _versaoBaixada = versao;
    _log('pacote da versão $versao baixado; aguardando a hora de aplicar');
    return ResultadoAtualizacao.baixada;
  });

  /// A última versão que [baixarSeHouver] deixou pronta.
  String? get versaoBaixada => _versaoBaixada;
  String? _versaoBaixada;

  /// A versão instalada segundo o Velopack, ou `null` se ele não está pronto.
  /// Mais confiável que o número gravado no build: os ensaios do CI empacotam
  /// o mesmo binário com versões diferentes.
  Future<String?> versaoInstalada() async {
    if (await preparar() != null) return null;
    try {
      final versao = (await gateway.versaoInstalada()).trim();
      return versao.isEmpty ? null : versao;
    } catch (e) {
      _log('versão instalada ilegível: $e');
      return null;
    }
  }

  /// Aplica a versão nova e reinicia. Voltar daqui é sinal de que o processo
  /// não saiu (o feed perdeu a versão, ou a aplicação falhou).
  Future<ResultadoAtualizacao> aplicar() => _sozinho(() async {
    _log('aplicando a versão nova e reiniciando');
    await gateway.atualizarEReiniciar();
    return ResultadoAtualizacao.atualizando;
  });

  Future<ResultadoAtualizacao> _sozinho(
    Future<ResultadoAtualizacao> Function() acao,
  ) async {
    if (_ocupado) return ResultadoAtualizacao.emAndamento;
    _ocupado = true;
    try {
      final motivo = await preparar();
      if (motivo != null) return motivo;
      return await acao();
    } catch (e) {
      _log('falha na atualização automática: $e');
      return ResultadoAtualizacao.falhou;
    } finally {
      _ocupado = false;
    }
  }

  static void _log(String msg) =>
      developer.log(msg, name: 'smart_core_tenant.update');
}
