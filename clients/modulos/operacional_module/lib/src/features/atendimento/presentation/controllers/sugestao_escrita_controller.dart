import 'dart:async';
import 'dart:developer' as developer;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/errors/atendimento_errors.dart';
import '../../domain/model/sugestao_escrita.dart';
import '../../domain/parameters/sugestao_escrita_parameters.dart';
import '../../domain/usecases/atendimento_usecases.dart';

enum FaseDaSugestao {
  /// Nada à mostra: desligada, esperando a pausa ou dispensada.
  ociosa,

  /// Primeiro uso neste aparelho: a pessoa ainda não soube que o texto vai à
  /// IA, e nada foi enviado.
  aviso,
  pedindo,
  pronta,

  /// A sugestão entrou no campo e ainda dá para desfazer.
  usada,
}

@immutable
final class SugestaoEscritaEstado {
  /// Nula até o servidor responder. Servidor antigo nunca responde.
  final PreferenciaDeSugestao? preferencia;
  final FaseDaSugestao fase;

  /// Só em [FaseDaSugestao.pronta].
  final String sugestao;

  const SugestaoEscritaEstado({
    this.preferencia,
    this.fase = FaseDaSugestao.ociosa,
    this.sugestao = '',
  });

  /// O controle aparece no chat?
  bool get disponivel => preferencia?.disponivel ?? false;
  bool get ligada => disponivel && preferencia!.ligada;
}

/// Plano 46 — a sugestão de escrita de uma conversa.
///
/// Separado do `ChatController` de propósito: nada aqui pode atrasar nem
/// impedir o envio. Falha, limite e demora só deixam a sugestão de aparecer.
///
/// O texto digitado e a sugestão nunca vão a log: só a situação e a duração.
final class SugestaoEscritaController extends Cubit<SugestaoEscritaEstado> {
  final int _atendimentoId;

  /// O campo do compositor. A troca feita por aqui não dispara o `onChanged`
  /// dele, e é por isso que usar a sugestão não pede outra.
  final TextEditingController _campo;
  final ObterSugestaoEscritaUsecase _obter;
  final DefinirSugestaoEscritaUsecase _definir;
  final SugerirEscritaUsecase _sugerir;
  final VoidCallback? _aoEntenderAviso;

  bool _avisoVisto;
  bool _conectado = true;
  bool _modoNota = false;

  Timer? _pausa;
  Timer? _fimDoDesfazer;

  /// Sobe a cada tecla, pedido ou interrupção: resposta de uma versão anterior
  /// é descartada.
  int _versao = 0;

  /// O campo como estava antes de usar a sugestão.
  TextEditingValue? _original;

  static const _janelaDoDesfazer = Duration(seconds: 10);

  SugestaoEscritaController({
    required this._atendimentoId,
    required this._campo,
    required ObterSugestaoEscritaUsecase obterUsecase,
    required DefinirSugestaoEscritaUsecase definirUsecase,
    required SugerirEscritaUsecase sugerirUsecase,
    bool avisoVisto = false,
    this._aoEntenderAviso,
  }) : _obter = obterUsecase,
       _definir = definirUsecase,
       _sugerir = sugerirUsecase,
       _avisoVisto = avisoVisto,
       super(const SugestaoEscritaEstado());

  /// Pergunta ao servidor o que vale nesta conversa. Falhou, o controle não
  /// aparece e a conversa segue igual.
  Future<void> carregar() async {
    final resposta = await _obter(
      ObterSugestaoEscritaParameters(atendimentoId: _atendimentoId),
    );
    if (isClosed) return;
    if (resposta case Success(:final value)) _trocarPreferencia(value);
  }

  /// Sem conexão não há pedido; na volta, tenta de novo a preferência que não
  /// carregou.
  void aoMudarConexao({required bool conectado}) {
    if (conectado == _conectado) return;
    _conectado = conectado;
    if (conectado && state.preferencia == null) unawaited(carregar());
  }

  /// Nota interna não usa IA.
  void aoTrocarModo({required bool nota}) {
    if (nota == _modoNota) return;
    _modoNota = nota;
    parar();
  }

  /// Cada tecla (ou colagem) descarta o que houver e reinicia a contagem.
  void aoDigitar() {
    // O aviso só sai com uma resposta: sumir a cada tecla o faria piscar.
    if (state.fase == FaseDaSugestao.aviso) return;
    parar();
    _agendar();
  }

  /// Interrompe tudo: envio, troca de modo, desligamento.
  void parar() {
    _pausa?.cancel();
    _fimDoDesfazer?.cancel();
    _versao++;
    _original = null;
    if (state.fase != FaseDaSugestao.ociosa) _mudarFase(FaseDaSugestao.ociosa);
  }

  void _agendar() {
    if (!state.ligada || !_conectado || _modoNota) return;
    if (!state.preferencia!.aceita(_campo.text)) return;
    _pausa = Timer(state.preferencia!.pausa, _aoPausar);
  }

  void _aoPausar() {
    if (_acentoEmComposicao) return _agendar();
    if (!_avisoVisto) return _mudarFase(FaseDaSugestao.aviso);
    unawaited(_pedir());
  }

  /// No celular o teclado mantém a última palavra em composição o tempo todo;
  /// só no computador isso quer dizer que a letra ainda não ficou pronta.
  bool get _acentoEmComposicao =>
      defaultTargetPlatform != TargetPlatform.android &&
      defaultTargetPlatform != TargetPlatform.iOS &&
      _campo.value.isComposingRangeValid &&
      !_campo.value.composing.isCollapsed;

  Future<void> _pedir() async {
    final versao = ++_versao;
    final texto = _campo.text.trim();
    _mudarFase(FaseDaSugestao.pedindo);
    final relogio = Stopwatch()..start();
    final resposta = await _sugerir(
      SugerirEscritaParameters(atendimentoId: _atendimentoId, texto: texto),
    );
    final sugestao = switch (resposta) {
      Success(:final value) => value,
      Failure() => const SugestaoDeEscrita(SituacaoDaSugestao.indisponivel),
    };
    developer.log(
      'sugestão de escrita: ${sugestao.situacao.name}',
      name: 'operacional_module.sugestao_escrita',
      error: 'duracao_ms=${relogio.elapsedMilliseconds}',
    );
    if (isClosed || versao != _versao) return;
    if (sugestao.situacao == SituacaoDaSugestao.sugerida &&
        sugestao.texto.trim().isNotEmpty &&
        sugestao.texto.trim() != texto) {
      return _mudarFase(FaseDaSugestao.pronta, sugestao: sugestao.texto);
    }
    _mudarFase(FaseDaSugestao.ociosa);
    // A empresa bloqueou com a conversa aberta: o controle tem de sumir.
    if (sugestao.situacao == SituacaoDaSugestao.desligada) await carregar();
  }

  /// Troca o texto inteiro. Outro pedido, só depois da próxima tecla.
  void usar() {
    if (state.fase != FaseDaSugestao.pronta) return;
    final novo = state.sugestao;
    _original = _campo.value;
    _campo.value = TextEditingValue(
      text: novo,
      selection: TextSelection.collapsed(offset: novo.length),
    );
    _mudarFase(FaseDaSugestao.usada);
    _fimDoDesfazer = Timer(_janelaDoDesfazer, parar);
  }

  void desfazer() {
    final original = _original;
    if (original == null) return;
    _campo.value = original;
    parar();
  }

  void dispensar() => parar();

  /// A pessoa soube para onde vai o texto: o pedido que esperava segue.
  void entenderAviso() {
    if (state.fase != FaseDaSugestao.aviso) return;
    _avisoVisto = true;
    _aoEntenderAviso?.call();
    if (_modoNota || !_conectado || !state.preferencia!.aceita(_campo.text)) {
      return parar();
    }
    unawaited(_pedir());
  }

  /// Liga ou desliga nesta conversa ou em [todas]. Devolve o erro para a tela
  /// mostrar: aqui foi a pessoa quem pediu.
  Future<SugestaoEscritaError?> definir({
    required bool ligada,
    bool todas = false,
  }) async {
    final resposta = await _definir(
      DefinirSugestaoEscritaParameters(
        ligada: ligada,
        atendimentoId: todas ? null : _atendimentoId,
      ),
    );
    if (isClosed) return null;
    if (resposta case Failure(:final error)) return error;
    final atual = state.preferencia;
    if (atual == null) return null;
    _trocarPreferencia(
      PreferenciaDeSugestao(
        disponivel: atual.disponivel,
        ligada: ligada,
        origem: todas
            ? OrigemDaPreferencia.usuario
            : OrigemDaPreferencia.conversa,
        pausa: atual.pausa,
        minCaracteres: atual.minCaracteres,
        maxCaracteres: atual.maxCaracteres,
      ),
    );
    // Ligou com o texto já escrito: vale para ele também.
    if (ligada) _agendar();
    return null;
  }

  void _trocarPreferencia(PreferenciaDeSugestao nova) {
    parar();
    emit(SugestaoEscritaEstado(preferencia: nova));
  }

  void _mudarFase(FaseDaSugestao fase, {String sugestao = ''}) => emit(
    SugestaoEscritaEstado(
      preferencia: state.preferencia,
      fase: fase,
      sugestao: sugestao,
    ),
  );

  @override
  Future<void> close() {
    _pausa?.cancel();
    _fimDoDesfazer?.cancel();
    return super.close();
  }
}
